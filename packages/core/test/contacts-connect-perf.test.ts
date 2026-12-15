import { afterEach, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { ContactInvite, ContactTailscale, ContactsState } from '@boite/contracts';
import { ContactFunnel } from '../src/contacts/funnel.ts';
import { funnelProbe } from '../src/contacts/funnel-check.ts';
import { DEVICE_CACHE_MS, TailscaleClient } from '../src/contacts/tailscale.ts';
import { TAILSCALE_CACHE_MS, TailscaleStateCache } from '../src/contacts/tailscale-cache.ts';
import { CONTACT_JOIN_ROUTE, CONTACT_LINK_ROUTE } from '../src/contacts/store.ts';
import { ROUTE } from '../src/coordination-wire.ts';
import { badNetwork } from './bad-network.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const dirs: string[] = [];
const cores: TestCore[] = [];
const nets: ReturnType<typeof badNetwork>[] = [];

function scratch(): string {
  const dir = mkdtempSync(join(tmpdir(), 'boite-contacts-perf-'));
  dirs.push(dir);
  return dir;
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

afterEach(async () => {
  for (const net of nets.splice(0)) net.stop();
  for (const core of cores.splice(0)) await core.stop();
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true });
});

test('TailscaleClient.state() fetches devices and acl concurrently and keeps fqdn when acl fails', async () => {
  const dir = scratch();
  const devicesStarted = deferred<void>();
  const aclStarted = deferred<void>();
  const releaseDevices = deferred<Response>();
  const releaseAcl = deferred<Response>();
  let aclFailed = false;
  const seen: string[] = [];

  const client = new TailscaleClient(dir, async (url) => {
    seen.push(url);
    if (url.endsWith('/tailnet/-/devices')) {
      if (aclFailed) {
        return Response.json({
          devices: [{ nodeId: 'nStudio', name: 'studio.tail1234.ts.net.', addresses: ['100.101.102.103'], tags: ['tag:boite'] }],
        });
      }
      devicesStarted.resolve();
      return releaseDevices.promise;
    }
    if (url.endsWith('/tailnet/-/acl')) {
      if (aclFailed) return new Response('denied', { status: 403 });
      aclStarted.resolve();
      return releaseAcl.promise;
    }
    throw new Error(`unexpected url ${url}`);
  });
  client.setKey('tskey-api-perf1234567890-ABCDEF');

  const warnings: string[] = [];
  const pending = client.state('100.101.102.103', 4317, msg => warnings.push(msg));
  // Both requests must be in flight concurrently before either resolves.
  await Promise.all([devicesStarted.promise, aclStarted.promise]);
  expect(seen).toEqual([
    'https://api.tailscale.com/api/v2/tailnet/-/devices',
    'https://api.tailscale.com/api/v2/tailnet/-/acl',
  ]);
  releaseDevices.resolve(Response.json({
    devices: [{ nodeId: 'nStudio', name: 'studio.tail1234.ts.net.', addresses: ['100.101.102.103'], tags: ['tag:boite'] }],
  }));
  releaseAcl.resolve(Response.json({
    grants: [{ src: ['autogroup:shared'], dst: ['tag:boite'], ip: ['tcp:4317'] }],
  }));

  expect(await pending).toEqual({ fqdn: 'studio.tail1234.ts.net', apiKey: true, policy: 'restricted' });
  expect(warnings).toEqual([]);

  // Partial failure: if only /acl fails, fqdn from /devices is still returned.
  aclFailed = true;
  const partialWarnings: string[] = [];
  const partial = await client.state('100.101.102.103', 4317, msg => partialWarnings.push(msg));
  expect(partial).toEqual({ fqdn: 'studio.tail1234.ts.net', apiKey: true, policy: 'unknown' });
  expect(partialWarnings.length).toBe(1);
});

test('TailscaleClient.shareFor() reuses cached device id, recovers if node id rotated, and clears cache on setKey()', async () => {
  const dir = scratch();
  const calls: string[] = [];
  let currentNodeId = 'nOld';
  let failOldNode = false;

  const client = new TailscaleClient(dir, async (url, init) => {
    const method = init?.method ?? 'GET';
    calls.push(`${method} ${url}`);
    if (url.endsWith('/tailnet/-/devices')) {
      return Response.json({
        devices: [{ nodeId: currentNodeId, name: 'studio.tail1234.ts.net.', addresses: ['100.101.102.103'], tags: [] }],
      });
    }
    if (url.endsWith('/device/nOld/device-invites')) {
      if (failOldNode) return new Response('not found', { status: 404 });
      return Response.json([{ inviteUrl: 'https://login.tailscale.com/admin/invite/old' }]);
    }
    if (url.endsWith('/device/nNew/device-invites')) {
      return Response.json([{ inviteUrl: 'https://login.tailscale.com/admin/invite/new' }]);
    }
    throw new Error(`unexpected ${method} ${url}`);
  });
  client.setKey('tskey-api-perf1234567890-ABCDEF');

  // Warm the device cache via device().
  await client.device('100.101.102.103');
  calls.length = 0;

  // shareFor() reuses the cached node id without fetching /devices again.
  expect(await client.shareFor('100.101.102.103')).toEqual({
    status: 'created',
    url: 'https://login.tailscale.com/admin/invite/old',
  });
  expect(calls).toEqual(['POST https://api.tailscale.com/api/v2/device/nOld/device-invites']);

  // If the cached node id rotated and createShare fails, shareFor refreshes once and succeeds on the new id.
  calls.length = 0;
  failOldNode = true;
  currentNodeId = 'nNew';
  expect(await client.shareFor('100.101.102.103')).toEqual({
    status: 'created',
    url: 'https://login.tailscale.com/admin/invite/new',
  });
  expect(calls).toEqual([
    'POST https://api.tailscale.com/api/v2/device/nOld/device-invites',
    'GET https://api.tailscale.com/api/v2/tailnet/-/devices',
    'POST https://api.tailscale.com/api/v2/device/nNew/device-invites',
  ]);

  // Changing the API key invalidates the device cache.
  calls.length = 0;
  client.setKey('tskey-api-perf0987654321-ZYXWVU');
  expect(await client.shareFor('100.101.102.103')).toEqual({
    status: 'created',
    url: 'https://login.tailscale.com/admin/invite/new',
  });
  expect(calls).toEqual([
    'GET https://api.tailscale.com/api/v2/tailnet/-/devices',
    'POST https://api.tailscale.com/api/v2/device/nNew/device-invites',
  ]);
});

test('ContactStore.tailscaleState() deduplicates concurrent cold opens and reuses cached fqdn on invite', async () => {
  const h = await startTestCore();
  cores.push(h);
  const client = await h.connect();
  h.core.contacts.tailscale.setKey('tskey-api-perf1234567890-ABCDEF');

  let stateCalls = 0;
  const gate = deferred<ContactTailscale>();
  h.core.contacts.tailscale.state = async () => {
    stateCalls += 1;
    return gate.promise;
  };

  // Three concurrent contacts.get calls share one in-flight Tailscale lookup.
  const p1 = client.call('contacts.get', {}) as Promise<ContactsState>;
  const p2 = client.call('contacts.get', {}) as Promise<ContactsState>;
  const p3 = client.call('contacts.get', {}) as Promise<ContactsState>;
  await waitFor(() => stateCalls === 1);
  gate.resolve({ fqdn: 'desk.tail0000.ts.net', apiKey: true, policy: 'restricted' });
  const results = await Promise.all([p1, p2, p3]);
  expect(stateCalls).toBe(1);
  for (const state of results) expect(state.tailscale.fqdn).toBe('desk.tail0000.ts.net');

  // Same-tailnet invite reuses the cached fqdn without another tailscale.state() call.
  const invite = await client.call('contacts.invite', { share: false, internet: false }) as ContactInvite;
  expect(invite.via).toBe('tailnet');
  expect(invite.share).toEqual({ status: 'none' });
  expect(stateCalls).toBe(1);
});

test('initial join sync, first private message, and clean-cut reconnect ride the duplex WebSocket with zero direct HTTP fallbacks', async () => {
  const host = await startTestCore();
  const guest = await startTestCore();
  cores.push(host, guest);
  const net = badNetwork(host.url, { connectMs: 5, latencyMs: 3 });
  nets.push(net);
  host.core.contacts.selfUrl = async () => net.url;

  const hostClient = await host.connect();
  const guestClient = await guest.connect();
  const hostId = host.core.coordination.card().coreId;
  const guestId = guest.core.coordination.card().coreId;

  let directHttpFallbacks = 0;
  const origHttp = host.core.coordination.http.bind(host.core.coordination);
  host.core.coordination.http = (req: Request) => {
    if (new URL(req.url).port !== '') directHttpFallbacks += 1;
    return origHttp(req);
  };

  const { link } = await hostClient.call('contacts.invite', { share: false, internet: false }) as ContactInvite;
  await guestClient.call('contacts.join', { link });

  await waitFor(() =>
    host.core.contacts.linked(guestId)
    && guest.core.contacts.linkOf(hostId) === 'connected'
    && guest.core.coordination.bridge.available(hostId)
    && guest.core.contacts.find(hostId)?.capabilities?.directMessages === 1
    && guest.core.contacts.find(hostId)?.syncPending === undefined,
  );

  await guestClient.call('contacts.message', { coreId: hostId, requestId: 'msg-1', text: 'over duplex ws' });
  await waitFor(() => guest.core.contacts.messages.history({ coreId: hostId }).messages.some(m => m.id === 'msg-1' && m.status === 'delivered'));
  expect(directHttpFallbacks).toBe(0);

  // Clean cut reconnect must also sync over the new duplex WebSocket with 0 HTTP fallbacks.
  net.cut();
  await waitFor(() => !host.core.contacts.linked(guestId), 2000).catch(() => {});
  await waitFor(() =>
    host.core.contacts.linked(guestId)
    && guest.core.contacts.linkOf(hostId) === 'connected'
    && guest.core.coordination.bridge.available(hostId)
    && guest.core.contacts.find(hostId)?.syncPending === undefined,
  );
  expect(directHttpFallbacks).toBe(0);
});

test('contacts-off policy still blocks dials and messages while clearing pending retries', async () => {
  const host = await startTestCore();
  const guest = await startTestCore();
  cores.push(host, guest);
  const net = badNetwork(host.url, { connectMs: 5, latencyMs: 2 });
  nets.push(net);
  host.core.contacts.selfUrl = async () => net.url;

  const hostClient = await host.connect();
  const guestClient = await guest.connect();
  const hostId = host.core.coordination.card().coreId;
  const { link } = await hostClient.call('contacts.invite', { share: false, internet: false }) as ContactInvite;
  await guestClient.call('contacts.join', { link });
  await waitFor(() => guest.core.contacts.find(hostId)?.capabilities?.directMessages === 1);

  // Switch contacts off on guest: link drops and contacts.message is refused.
  await guestClient.call('settings.set', { contacts: false });
  await waitFor(() => guest.core.contacts.links.dialing(hostId) === undefined && !host.core.contacts.linked(guest.core.coordination.card().coreId));
  expect(await thrown(guestClient.call('contacts.message', { coreId: hostId, requestId: 'blocked', text: 'nope' }))).toThrow(/contacts/i);

  // Switch contacts back on: link recovers cleanly.
  await guestClient.call('settings.set', { contacts: true });
  await waitFor(() => guest.core.contacts.linkOf(hostId) === 'connected' && guest.core.coordination.bridge.available(hostId));
});

test('funnelProbe() probes candidate IPs concurrently and resolves ready when a healthy IP answers while primary stalls', async () => {
  const never = deferred<null>();
  const started: string[] = [];
  const probe = funnelProbe(
    async () => ['192.0.2.1', '192.0.2.2'],
    async (address) => {
      started.push(address);
      if (address === '192.0.2.1') return never.promise;
      return { status: 403, body: 'x-boite-peer: expected a core id' };
    },
  );

  const status = await probe('https://desk.tail0000.ts.net:8443', CONTACT_JOIN_ROUTE);
  expect(status).toBe('ready');
  expect(started).toEqual(['192.0.2.1', '192.0.2.2']);
  never.resolve(null);
});

test('ContactFunnel.watch() probes early while publication is pending', async () => {
  const h = await startTestCore();
  cores.push(h);
  const dir = scratch();
  const statePath = join(dir, 'state.json');
  writeFileSync(statePath, JSON.stringify({
    serve: {},
    status: { BackendState: 'Running', Self: { DNSName: 'desk.tail0000.ts.net.' }, CertDomains: ['desk.tail0000.ts.net'], CurrentTailnet: { MagicDNSEnabled: true } },
  }));
  const fakeCli = join(import.meta.dir, 'fixtures/fake-tailscale.ts');

  let probes = 0;
  const funnel = new ContactFunnel(
    h.core,
    [CONTACT_JOIN_ROUTE, CONTACT_LINK_ROUTE, ROUTE],
    () => [process.execPath, fakeCli, statePath],
    async () => {
      probes += 1;
      return probes >= 3 ? 'ready' : 'unpublished';
    },
    { checkMs: 60_000, soonMs: 10_000, soonForMs: 30_000, repairAfterMs: 600_000, giveUpMs: 3_600_000 },
  );
  const url = await funnel.open();
  funnel.watch(url);
  // With exponential ramp (50ms -> 100ms), 3 probes complete well before a single 10s flat soonMs interval.
  await waitFor(() => funnel.state()?.status === 'ready', 5000);
  expect(probes).toBe(3);
  funnel.stop();
  await funnel.close();
});

test('expired Tailscale name and device caches are never accepted even while a refresh is in flight', async () => {
  const dir = scratch();
  let clock = 1_000;
  const calls: string[] = [];
  let deviceId = 'nOld';
  const client = new TailscaleClient(dir, async (url, init) => {
    calls.push(`${init?.method ?? 'GET'} ${url}`);
    if (url.endsWith('/tailnet/-/devices')) {
      return Response.json({
        devices: [{ nodeId: deviceId, name: `${deviceId}.tail1234.ts.net.`, addresses: ['100.101.102.103'], tags: [] }],
      });
    }
    if (url.endsWith(`/device/${deviceId}/device-invites`)) {
      return Response.json([{ inviteUrl: `https://login.tailscale.com/admin/invite/${deviceId}` }]);
    }
    throw new Error(`unexpected ${url}`);
  }, () => clock);
  client.setKey('tskey-api-perf1234567890-ABCDEF');

  // 1. Expired device cache forces a fresh /devices fetch in shareFor().
  await client.device('100.101.102.103');
  calls.length = 0;
  clock += DEVICE_CACHE_MS;
  deviceId = 'nFresh';
  expect(await client.shareFor('100.101.102.103')).toEqual({
    status: 'created',
    url: 'https://login.tailscale.com/admin/invite/nFresh',
  });
  expect(calls).toEqual([
    'GET https://api.tailscale.com/api/v2/tailnet/-/devices',
    'POST https://api.tailscale.com/api/v2/device/nFresh/device-invites',
  ]);

  // 2. Expired TailscaleStateCache never serves stale fqdn to get(false), even while a refresh is already in flight.
  let stateCalls = 0;
  const refreshGate = deferred<ContactTailscale>();
  client.state = async () => {
    stateCalls += 1;
    if (stateCalls === 1) return { fqdn: 'old.tail1234.ts.net', apiKey: true, policy: 'restricted' };
    return refreshGate.promise;
  };
  const cache = new TailscaleStateCache(client, {
    port: () => 4317,
    closed: () => false,
    warn: () => {},
    changed: () => {},
    onFqdnChanged: () => {},
  }, () => clock);

  expect(await cache.get(false)).toEqual({ fqdn: 'old.tail1234.ts.net', apiKey: true, policy: 'restricted' });
  expect(stateCalls).toBe(1);

  // Advance past TTL: start a refresh and verify a concurrent get(false) awaits the fresh value instead of returning 'old'.
  clock += TAILSCALE_CACHE_MS;
  const firstExpiredRead = cache.get(false);
  const secondExpiredRead = cache.get(false);
  expect(stateCalls).toBe(2);

  let settledEarly = false;
  void secondExpiredRead.then(() => { settledEarly = true; });
  await Promise.resolve();
  expect(settledEarly).toBe(false);

  refreshGate.resolve({ fqdn: 'fresh.tail1234.ts.net', apiKey: true, policy: 'restricted' });
  expect(await firstExpiredRead).toEqual({ fqdn: 'fresh.tail1234.ts.net', apiKey: true, policy: 'restricted' });
  expect(await secondExpiredRead).toEqual({ fqdn: 'fresh.tail1234.ts.net', apiKey: true, policy: 'restricted' });
  expect(stateCalls).toBe(2);
});


test('a late device response cannot repopulate the cache after a key change', async () => {
  const pending = deferred<Response>();
  const calls: string[] = [];
  const client = new TailscaleClient(scratch(), async url => {
    calls.push(url);
    if (calls.length === 1) return pending.promise;
    if (url.endsWith('/devices')) return Response.json({ devices: [{ nodeId: 'new', name: 'new.ts.net', addresses: ['100.101.102.103'] }] });
    return new Response(null, { status: 503 });
  });
  client.setKey('tskey-api-testold00000');
  const late = client.device('100.101.102.103');
  client.setKey('tskey-api-testnew00000');
  pending.resolve(Response.json({ devices: [{ nodeId: 'old', name: 'old.ts.net', addresses: ['100.101.102.103'] }] }));
  await late.catch(() => {});
  expect((await client.shareFor('100.101.102.103')).status).toBe('manual');
  expect(calls.map(url => new URL(url).pathname)).toEqual([
    '/api/v2/tailnet/-/devices', '/api/v2/tailnet/-/devices', '/api/v2/device/new/device-invites',
  ]);
});
