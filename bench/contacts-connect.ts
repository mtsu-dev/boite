/**
 * Repeatable end-to-end contact connection benchmark on isolated loopback cores
 * with controlled Tailscale API, MagicDNS, Funnel CLI, and TCP relay fixtures.
 * Never touches real user data, real Tailscale interfaces, or external networks.
 *
 * Usage:
 *   bun run bench/contacts-connect.ts [--runs 3] [--api-rtt-ms 40] [--scenario <name>] [--json]
 */
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { createSocket } from 'node:dgram';
import { cpus, tmpdir } from 'node:os';
import { join } from 'node:path';
import { performance } from 'node:perf_hooks';
import { mock } from 'bun:test';
import type { ContactInvite, ContactMessage, ContactsState } from '../packages/contracts/src/index.ts';
import { median, percentile } from './lib/report.ts';

const FAKE_TAILNET_IP = '100.101.102.103';
const FAKE_FQDN = 'desk.tail0000.ts.net';
const FAKE_API_KEY = 'tskey-api-bench1234567890-ABCDEFGH';

let fakeTailnetIp: string | null = null;
let magicDnsTarget: { host: string; port: number } | null = null;
let magicDnsLookups = 0;

const realAddresses = await import('../packages/core/src/group/addresses.ts');
const realMagicName = realAddresses.magicName;
mock.module('../packages/core/src/group/addresses.ts', () => ({
  ...realAddresses,
  tailnetAddress: () => fakeTailnetIp,
  magicName: (ip: string, server?: { host: string; port: number }) => {
    magicDnsLookups += 1;
    if (magicDnsTarget === null) return Promise.resolve(null);
    return realMagicName(ip, server ?? magicDnsTarget);
  },
}));

const { ContactFunnel } = await import('../packages/core/src/contacts/funnel.ts');
const { funnelProbe } = await import('../packages/core/src/contacts/funnel-check.ts');
const { CONTACT_JOIN_ROUTE } = await import('../packages/core/src/contacts/join.ts');
const { CONTACT_LINK_ROUTE } = await import('../packages/core/src/contacts/store.ts');
const { ROUTE } = await import('../packages/core/src/coordination-wire.ts');
const { badNetwork } = await import('../packages/core/test/bad-network.ts');
const { removeDir, startTestCore } = await import('../packages/core/test/harness.ts');

const FAKE_CLI = join(import.meta.dir, '..', 'packages', 'core', 'test', 'fixtures', 'fake-tailscale.ts');
const FUNNEL_PATHS = [CONTACT_JOIN_ROUTE, CONTACT_LINK_ROUTE, ROUTE] as const;

interface Options {
  runs: number;
  apiRttMs: number;
  scenario: string | null;
  json: boolean;
}

function parseArgs(argv: string[]): Options {
  let runs = 3;
  let apiRttMs = 40;
  let scenario: string | null = null;
  let json = false;
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--runs') runs = Number(argv[++i]);
    else if (arg === '--api-rtt-ms') apiRttMs = Number(argv[++i]);
    else if (arg === '--scenario' && argv[i + 1]) scenario = argv[++i]!;
    else if (arg === '--json') json = true;
    else throw new Error(`Unknown or incomplete option: ${arg}`);
  }
  if (!Number.isSafeInteger(runs) || runs < 1) throw new Error('--runs expects a positive integer');
  if (!Number.isFinite(apiRttMs) || apiRttMs < 0) throw new Error('--api-rtt-ms expects a nonnegative delay');
  return { runs, apiRttMs, scenario, json };
}

interface MockTailscaleApi {
  url: string;
  calls: string[];
  reset(): void;
  stop(): void;
}

/** Local loopback Tailscale API server with controlled per-request RTT and call log. */
function startMockTailscaleApi(rttMs: number): MockTailscaleApi {
  const calls: string[] = [];
  let inviteSeq = 0;
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(request) {
      const url = new URL(request.url);
      calls.push(`${request.method} ${url.pathname}`);
      if (rttMs > 0) await Bun.sleep(rttMs);
      if (request.method === 'GET' && url.pathname === '/api/v2/tailnet/-/devices') {
        return Response.json({
          devices: [
            { nodeId: 'nOther', name: 'other.tail0000.ts.net.', addresses: ['100.64.0.9'], tags: [] },
            { nodeId: 'nBench', name: `${FAKE_FQDN}.`, addresses: [FAKE_TAILNET_IP], tags: ['tag:boite'] },
          ],
        });
      }
      if (request.method === 'GET' && url.pathname === '/api/v2/tailnet/-/acl') {
        return Response.json({
          acls: [{ action: 'accept', src: ['autogroup:shared'], dst: [`${FAKE_TAILNET_IP}:4317`] }],
        });
      }
      if (request.method === 'POST' && /^\/api\/v2\/device\/[^/]+\/device-invites$/.test(url.pathname)) {
        inviteSeq += 1;
        return Response.json([{ inviteUrl: `https://login.tailscale.com/admin/invite/bench-${inviteSeq}` }]);
      }
      if (request.method === 'POST' && url.pathname === '/api/v2/device-invites/-/accept') {
        return new Response('', { status: 200 });
      }
      return new Response('not found', { status: 404 });
    },
  });
  return {
    url: `http://127.0.0.1:${server.port}`,
    calls,
    reset() { calls.length = 0; },
    stop() { server.stop(true); },
  };
}

/** Keep a UDP port open without answering, forcing the real MagicDNS timeout. */
async function silentMagicDns(): Promise<{ port: number; stop(): void }> {
  const socket = createSocket('udp4');
  await new Promise<void>((resolve, reject) => {
    socket.once('error', reject);
    socket.bind(0, '127.0.0.1', resolve);
  });
  const address = socket.address();
  return { port: address.port, stop() { try { socket.close(); } catch { /* already closed */ } } };
}

/** Guards global fetch so Tailscale API calls hit loopback mock and no live internet calls escape. */
function installFetchGuard(apiBaseUrl: string): () => void {
  const realFetch = globalThis.fetch;
  globalThis.fetch = ((input: string | URL | Request, init?: RequestInit) => {
    const rawUrl = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
    if (rawUrl.startsWith('https://api.tailscale.com/')) {
      const redirected = `${apiBaseUrl}${rawUrl.slice('https://api.tailscale.com'.length)}`;
      return realFetch(redirected, init);
    }
    const parsed = new URL(rawUrl);
    if (parsed.hostname === '127.0.0.1' || parsed.hostname === '::1' || parsed.hostname === 'localhost') {
      return realFetch(input, init);
    }
    throw new Error(`benchmark blocked outbound fetch to ${rawUrl}`);
  }) as typeof fetch;
  return () => { globalThis.fetch = realFetch; };
}

/** High-resolution predicate wait driven by core bus events plus a 2ms check fallback. */
function waitUntil(
  buses: { onAny(listener: (name: string) => void): () => void }[],
  predicate: () => boolean,
  timeoutMs = 15_000,
): Promise<void> {
  if (predicate()) return Promise.resolve();
  return new Promise((resolve, reject) => {
    let settled = false;
    const unsubs: (() => void)[] = [];
    const cleanup = () => {
      clearInterval(poll);
      clearTimeout(deadline);
      for (const unsub of unsubs) unsub();
    };
    const check = () => {
      if (settled) return;
      try {
        if (predicate()) {
          settled = true;
          cleanup();
          resolve();
        }
      } catch (error) {
        settled = true;
        cleanup();
        reject(error);
      }
    };
    for (const bus of buses) unsubs.push(bus.onAny(() => check()));
    const poll = setInterval(check, 2);
    const deadline = setTimeout(() => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(new Error(`waitUntil timed out after ${timeoutMs} ms`));
    }, timeoutMs);
  });
}

async function withFakeTailnet<T>(fn: () => Promise<T>): Promise<T> {
  const prevEnv = process.env.BOITE_TAILNET;
  fakeTailnetIp = FAKE_TAILNET_IP;
  delete process.env.BOITE_TAILNET;
  try {
    return await fn();
  } finally {
    fakeTailnetIp = null;
    if (prevEnv === undefined) delete process.env.BOITE_TAILNET;
    else process.env.BOITE_TAILNET = prevEnv;
  }
}

interface RunSample {
  metrics: Record<string, number>;
}

/** 1. Open Contacts (`contacts.get`) cold + 3-way concurrent fan-in with controlled Tailscale API. */
async function benchOpen(api: MockTailscaleApi): Promise<RunSample> {
  const h = await startTestCore();
  h.core.group.relisten = () => {};
  try {
    const client = await h.connect();
    h.core.contacts.tailscale.setKey(FAKE_API_KEY);
    // Warm up local WS RPC framing once so cold measurement isolates contacts.get Tailscale work.
    await client.call('settings.get', {});

    const result = await withFakeTailnet(async () => {
      // Cold single open
      api.reset();
      const t0 = performance.now();
      const state = await client.call('contacts.get', {}) as ContactsState;
      const coldMs = performance.now() - t0;
      const coldApiCalls = api.calls.length;
      if (state.tailscale.fqdn !== FAKE_FQDN || state.tailscale.policy !== 'open' || !state.tailscale.policyFix || !state.tailscale.apiKey) {
        throw new Error(`unexpected open state: ${JSON.stringify(state.tailscale)}`);
      }

      // Fresh core for 3-way concurrent cold open fan-in
      const h2 = await startTestCore();
      h2.core.group.relisten = () => {};
      try {
        const c2 = await h2.connect();
        h2.core.contacts.tailscale.setKey(FAKE_API_KEY);
        api.reset();
        const t1 = performance.now();
        const states = await Promise.all([
          c2.call('contacts.get', {}),
          c2.call('contacts.get', {}),
          c2.call('contacts.get', {}),
        ]) as ContactsState[];
        const concurrent3Ms = performance.now() - t1;
        const concurrent3ApiCalls = api.calls.length;
        for (const s of states) {
          if (s.tailscale.fqdn !== FAKE_FQDN || s.tailscale.policy !== 'open' || !s.tailscale.policyFix) {
            throw new Error(`unexpected concurrent open state: ${JSON.stringify(s.tailscale)}`);
          }
        }
        return { coldMs, coldApiCalls, concurrent3Ms, concurrent3ApiCalls };
      } finally {
        await h2.stop();
      }
    });

    return {
      metrics: {
        'open.coldMs': result.coldMs,
        'open.coldApiCalls': result.coldApiCalls,
        'open.concurrent3Ms': result.concurrent3Ms,
        'open.concurrent3ApiCalls': result.concurrent3ApiCalls,
      },
    };
  } finally {
    await h.stop();
  }
}

/** 2. Inventory and invite: Tailscale share, same-tailnet, Funnel, and LAN. */
async function benchInvite(api: MockTailscaleApi): Promise<RunSample> {
  const h = await startTestCore();
  h.core.group.relisten = () => {};
  const funnelDir = mkdtempSync(join(tmpdir(), 'boite-bench-funnel-'));
  const statePath = join(funnelDir, 'state.json');
  const writeState = (extra: Record<string, unknown> = {}) => writeFileSync(statePath, JSON.stringify({
    serve: {},
    status: { BackendState: 'Running', Self: { DNSName: `${FAKE_FQDN}.` }, CertDomains: [FAKE_FQDN], CurrentTailnet: { MagicDNSEnabled: true } },
    ...extra,
  }));
  const cliCalls = () => (existsSync(`${statePath}.log`) ? readFileSync(`${statePath}.log`, 'utf8').trim().split('\n').filter(Boolean).length : 0);

  try {
    const client = await h.connect();
    h.core.contacts.tailscale.setKey(FAKE_API_KEY);

    // 2a & 2b: Tailscale share + same-tailnet invite right after opening Contacts.
    const tailnetRes = await withFakeTailnet(async () => {
      api.reset();
      const openState = await client.call('contacts.get', {}) as ContactsState;
      if (openState.tailscale.fqdn !== FAKE_FQDN) throw new Error('expected fqdn on open');

      api.reset();
      const tShare = performance.now();
      const shareInvite = await client.call('contacts.invite', { share: true, internet: false }) as ContactInvite;
      const tailnetShareMs = performance.now() - tShare;
      const tailnetShareApiCalls = api.calls.length;
      if (shareInvite.via !== 'tailnet' || shareInvite.share.status !== 'created' || !shareInvite.share.url.startsWith('https://login.tailscale.com/')) {
        throw new Error(`unexpected share invite: ${JSON.stringify(shareInvite)}`);
      }

      api.reset();
      const tDirect = performance.now();
      const directInvite = await client.call('contacts.invite', { share: false, internet: false }) as ContactInvite;
      const tailnetDirectMs = performance.now() - tDirect;
      const tailnetDirectApiCalls = api.calls.length;
      if (directInvite.via !== 'tailnet' || directInvite.share.status !== 'none') {
        throw new Error(`unexpected direct invite: ${JSON.stringify(directInvite)}`);
      }

      return { tailnetShareMs, tailnetShareApiCalls, tailnetDirectMs, tailnetDirectApiCalls };
    });

    // 2c: Funnel invite (cold open + warm second invite) using fake-tailscale CLI fixture.
    writeState();
    const benchFunnel = new ContactFunnel(
      h.core,
      [...FUNNEL_PATHS],
      () => [process.execPath, FAKE_CLI, statePath],
      async () => 'ready',
    );
    h.core.contacts.internetUrl = () => benchFunnel.open();
    const beforeColdCli = cliCalls();
    const tFunnelCold = performance.now();
    const funnelInviteCold = await client.call('contacts.invite', { share: false, internet: true }) as ContactInvite;
    const funnelColdMs = performance.now() - tFunnelCold;
    const funnelColdCliCalls = cliCalls() - beforeColdCli;
    if (funnelInviteCold.via !== 'internet') throw new Error(`unexpected funnel cold invite: ${JSON.stringify(funnelInviteCold)}`);

    const beforeWarmCli = cliCalls();
    const tFunnelWarm = performance.now();
    const funnelInviteWarm = await client.call('contacts.invite', { share: false, internet: true }) as ContactInvite;
    const funnelWarmMs = performance.now() - tFunnelWarm;
    const funnelWarmCliCalls = cliCalls() - beforeWarmCli;
    if (funnelInviteWarm.via !== 'internet') throw new Error(`unexpected funnel warm invite: ${JSON.stringify(funnelInviteWarm)}`);

    // 2d: LAN invite with controlled loopback origin.
    h.core.contacts.lanUrl = async () => h.url;
    const tLan = performance.now();
    const lanInvite = await client.call('contacts.invite', { share: false, internet: false, lan: true }) as ContactInvite;
    const lanMs = performance.now() - tLan;
    if (lanInvite.via !== 'lan') throw new Error(`unexpected lan invite: ${JSON.stringify(lanInvite)}`);

    benchFunnel.stop();
    await benchFunnel.close().catch(() => {});

    return {
      metrics: {
        'invite.tailnetShareMs': tailnetRes.tailnetShareMs,
        'invite.tailnetShareApiCalls': tailnetRes.tailnetShareApiCalls,
        'invite.tailnetDirectMs': tailnetRes.tailnetDirectMs,
        'invite.tailnetDirectApiCalls': tailnetRes.tailnetDirectApiCalls,
        'invite.funnelColdMs': funnelColdMs,
        'invite.funnelColdCliCalls': funnelColdCliCalls,
        'invite.funnelWarmMs': funnelWarmMs,
        'invite.funnelWarmCliCalls': funnelWarmCliCalls,
        'invite.lanMs': lanMs,
      },
    };
  } finally {
    await h.stop();
    await removeDir(funnelDir);
  }
}

/**
 * 3. Join to connected + duplex + capabilities ready, AND 5a. Join -> first acknowledged private message.
 * Tests both warm-origin relay path and cold-MagicDNS host path (where silent MagicDNS stalls hostOrigin).
 */
async function benchJoinAndFirstMessage(): Promise<RunSample> {
  // Part A: Join over simulated relay/tailnet (`connectMs: 15, latencyMs: 5`) + first acked message.
  const host = await startTestCore();
  const guest = await startTestCore();
  const net = badNetwork(host.url, { connectMs: 15, latencyMs: 5 });
  try {
    host.core.contacts.selfUrl = async () => net.url;
    const hostClient = await host.connect();
    const guestClient = await guest.connect();
    const hostId = host.core.coordination.card().coreId;
    const guestId = guest.core.coordination.card().coreId;

    const { link } = await hostClient.call('contacts.invite', { share: false, internet: false }) as ContactInvite;
    let httpFallbacks = 0;
    const origHttp = host.core.coordination.http.bind(host.core.coordination);
    host.core.coordination.http = (req: Request) => {
      // Bridged WS frames call coordination.http with synthetic `http://127.0.0.1/coordination` (empty port); real HTTP POST fallbacks hit the bound port.
      if (new URL(req.url).port !== '') httpFallbacks += 1;
      return origHttp(req);
    };
    const openedBefore = net.opened();
    const tJoin = performance.now();
    await guestClient.call('contacts.join', { link });

    // Wait until guest has directMessages: 1 and immediately send first private message.
    await waitUntil([host.core.bus, guest.core.bus], () =>
      guest.core.contacts.find(hostId)?.capabilities?.directMessages === 1,
    );
    const tCapsReady = performance.now() - tJoin;

    const firstId = `bench-first-${Date.now()}`;
    await guestClient.call('contacts.message', { coreId: hostId, requestId: firstId, text: 'hello after join' });

    await waitUntil([host.core.bus, guest.core.bus], () => {
      const hostReady = host.core.contacts.linked(guestId) && host.core.contacts.find(guestId)?.capabilities?.directMessages === 1;
      const guestReady = guest.core.contacts.linkOf(hostId) === 'connected' && guest.core.coordination.bridge.available(hostId);
      const history = guest.core.contacts.messages.history({ coreId: hostId });
      const delivered = history.messages.some(m => m.id === firstId && m.status === 'delivered');
      return hostReady && guestReady && delivered;
    });
    const joinToFirstAckMs = performance.now() - tJoin;
    const extraTcpConns = Math.max(0, net.opened() - openedBefore - 2);
    const joinHttpFallbacks = httpFallbacks;

    // Validate host received the message in history.
    const hostHist = await hostClient.call('contacts.history', { coreId: guestId }) as { messages: ContactMessage[] };
    if (!hostHist.messages.some(m => m.id === firstId && m.text === 'hello after join' && m.direction === 'in')) {
      throw new Error('host did not receive first private message');
    }

    // Steady-state acked message over established duplex link.
    const steadyId = `bench-steady-${Date.now()}`;
    const tSteady = performance.now();
    await guestClient.call('contacts.message', { coreId: hostId, requestId: steadyId, text: 'steady ping' });
    await waitUntil([guest.core.bus], () =>
      guest.core.contacts.messages.history({ coreId: hostId }).messages.some(m => m.id === steadyId && m.status === 'delivered'),
    );
    const steadyAckMs = performance.now() - tSteady;
    const hostHist2 = await hostClient.call('contacts.history', { coreId: guestId }) as { messages: ContactMessage[] };
    if (!hostHist2.messages.some(m => m.id === steadyId && m.text === 'steady ping')) {
      throw new Error('host did not receive steady private message');
    }

    // Part B: Join when host has default tailnetOrigin & cold/silent MagicDNS (no Tailscale API key).
    const silentDns = await silentMagicDns();
    const host2 = await startTestCore();
    const guest2 = await startTestCore();
    const net2 = badNetwork(host2.url, { connectMs: 10, latencyMs: 3 });
    host2.core.group.relisten = () => {};
    guest2.core.group.relisten = () => {};
    let joinColdDnsToReadyMs = 0;
    try {
      const defaultSelfUrl = host2.core.contacts.selfUrl;
      host2.core.contacts.selfUrl = async () => net2.url;
      const hc2 = await host2.connect();
      const gc2 = await guest2.connect();
      const host2Id = host2.core.coordination.card().coreId;
      const guest2Id = guest2.core.coordination.card().coreId;
      const { link: link2 } = await hc2.call('contacts.invite', { share: false, internet: false }) as ContactInvite;
      // Restore real default tailnetOrigin on host before guest joins, simulating real host sync with cold MagicDNS.
      host2.core.contacts.selfUrl = defaultSelfUrl;
      magicDnsTarget = { host: '127.0.0.1', port: silentDns.port };

      joinColdDnsToReadyMs = await withFakeTailnet(async () => {
        const t0 = performance.now();
        await gc2.call('contacts.join', { link: link2 });
        await waitUntil([host2.core.bus, guest2.core.bus], () =>
          host2.core.contacts.linked(guest2Id)
          && guest2.core.contacts.linkOf(host2Id) === 'connected'
          && guest2.core.coordination.bridge.available(host2Id)
          && host2.core.contacts.find(guest2Id)?.capabilities?.directMessages === 1
          && guest2.core.contacts.find(host2Id)?.capabilities?.directMessages === 1,
        );
        return performance.now() - t0;
      });
    } finally {
      magicDnsTarget = null;
      net2.stop();
      await guest2.stop();
      await host2.stop();
      silentDns.stop();
    }

    return {
      metrics: {
        'join.capsReadyMs': tCapsReady,
        'join.toFirstAckMs': joinToFirstAckMs,
        'join.httpFallbacks': joinHttpFallbacks,
        'join.extraTcpConns': extraTcpConns,
        'join.coldMagicDnsToReadyMs': joinColdDnsToReadyMs,
        'message.steadyAckMs': steadyAckMs,
      },
    };
  } finally {
    net.stop();
    await guest.stop();
    await host.stop();
  }
}

/** 4. Reconnect: clean cut and transient drop (host down 25ms so immediate redial fails once). */
async function benchReconnect(): Promise<RunSample> {
  const host = await startTestCore();
  const guest = await startTestCore();
  const net = badNetwork(host.url, { connectMs: 5, latencyMs: 2 });
  try {
    host.core.contacts.selfUrl = async () => net.url;
    const hostClient = await host.connect();
    const guestClient = await guest.connect();
    const hostId = host.core.coordination.card().coreId;
    const guestId = guest.core.coordination.card().coreId;

    const { link } = await hostClient.call('contacts.invite', { share: false, internet: false }) as ContactInvite;
    await guestClient.call('contacts.join', { link });
    await waitUntil([host.core.bus, guest.core.bus], () =>
      host.core.contacts.linked(guestId)
      && guest.core.contacts.linkOf(hostId) === 'connected'
      && guest.core.coordination.bridge.available(hostId)
      && guest.core.contacts.find(hostId)?.syncPending === undefined,
    );

    let reconnectHttpFallbacks = 0;
    const origHttp = host.core.coordination.http.bind(host.core.coordination);
    host.core.coordination.http = (req: Request) => {
      if (new URL(req.url).port !== '') reconnectHttpFallbacks += 1;
      return origHttp(req);
    };

    // 4a: Clean cut while host stays up.
    const openedBeforeCut = net.opened();
    const tCut = performance.now();
    net.cut();
    await waitUntil([host.core.bus, guest.core.bus], () =>
      net.opened() > openedBeforeCut
      && host.core.contacts.linked(guestId)
      && guest.core.contacts.linkOf(hostId) === 'connected'
      && guest.core.coordination.bridge.available(hostId)
      && guest.core.contacts.find(hostId)?.syncPending === undefined,
    );
    const cleanCheck = await host.core.coordination.check(guestId);
    if (!cleanCheck.ok) throw new Error(`clean cut check failed: ${JSON.stringify(cleanCheck)}`);
    const cleanCutMs = performance.now() - tCut;
    const cleanCutHttpFallbacks = reconnectHttpFallbacks;
    const cleanCutExtraTcp = Math.max(0, net.opened() - openedBeforeCut - 1);

    // 4b: Transient drop (network down for 25ms, forcing first immediate redial to fail once -> tests backoff + timer).
    net.down = true;
    net.cut();
    await waitUntil([guest.core.bus], () => guest.core.contacts.linkOf(hostId) !== 'connected', 2000);
    await Bun.sleep(25);
    const tRecover = performance.now();
    net.down = false;
    await waitUntil([host.core.bus, guest.core.bus], () =>
      host.core.contacts.linked(guestId)
      && guest.core.contacts.linkOf(hostId) === 'connected'
      && guest.core.coordination.bridge.available(hostId),
    );
    const dropCheck = await host.core.coordination.check(guestId);
    if (!dropCheck.ok) throw new Error(`transient drop check failed: ${JSON.stringify(dropCheck)}`);
    const transientDropRecoveryMs = performance.now() - tRecover;

    return {
      metrics: {
        'reconnect.cleanCutMs': cleanCutMs,
        'reconnect.cleanCutHttpFallbacks': cleanCutHttpFallbacks,
        'reconnect.cleanCutExtraTcp': cleanCutExtraTcp,
        'reconnect.transientDropRecoveryMs': transientDropRecoveryMs,
      },
    };
  } finally {
    net.stop();
    await guest.stop();
    await host.stop();
  }
}

/** 6. Funnel readiness: watch detection lag after DNS publishes + dual-IP probe with stalled primary IP. */
async function benchFunnelReadiness(): Promise<RunSample> {
  const h = await startTestCore();
  const dir = mkdtempSync(join(tmpdir(), 'boite-bench-funnel-ready-'));
  const statePath = join(dir, 'state.json');
  writeFileSync(statePath, JSON.stringify({
    serve: {},
    status: { BackendState: 'Running', Self: { DNSName: `${FAKE_FQDN}.` }, CertDomains: [FAKE_FQDN], CurrentTailnet: { MagicDNSEnabled: true } },
  }));

  try {
    // 5a: Watch detection lag using default production TIMING.
    // 1st probe sees 'unpublished'; DNS becomes 'ready' 30ms after watch starts.
    let publishedAt = 0;
    let firstProbeDone = false;
    const subject = new ContactFunnel(
      h.core,
      [...FUNNEL_PATHS],
      () => [process.execPath, FAKE_CLI, statePath],
      async () => {
        if (!firstProbeDone) {
          firstProbeDone = true;
          return 'unpublished';
        }
        return performance.now() >= publishedAt ? 'ready' : 'unpublished';
      },
    );
    let watchDetectLagMs: number;
    try {
      const url = await subject.open();
      subject.changed = () => h.core.bus.emit('contacts.updated', {});
      publishedAt = performance.now() + 30;
      subject.watch(url);
      await waitUntil([h.core.bus], () => subject.state()?.status === 'ready', 15_000);
      watchDetectLagMs = Math.max(0, performance.now() - publishedAt);
    } finally {
      subject.stop();
      await subject.close().catch(() => {});
    }

    // 5b: funnelProbe with stalled/blackholed primary IP (500ms) and healthy secondary IP (5ms).
    const probe = funnelProbe(
      async () => ['192.0.2.1', '192.0.2.2'],
      async (address) => {
        if (address === '192.0.2.1') {
          await Bun.sleep(500);
          return null;
        }
        await Bun.sleep(5);
        return { status: 403, body: 'x-boite-peer: expected a core id' };
      },
    );
    const tProbe = performance.now();
    const status = await probe(`https://${FAKE_FQDN}:8443`, CONTACT_JOIN_ROUTE);
    const dualIpStallMs = performance.now() - tProbe;
    if (status !== 'ready') throw new Error(`expected funnelProbe ready, got ${status}`);

    return {
      metrics: {
        'funnel.watchDetectLagMs': watchDetectLagMs,
        'funnel.dualIpStallMs': dualIpStallMs,
      },
    };
  } finally {
    await h.stop();
    await removeDir(dir);
  }
}

interface ScenarioDef {
  name: string;
  run: (api: MockTailscaleApi) => Promise<RunSample>;
}

const SCENARIOS: ScenarioDef[] = [
  { name: 'open', run: benchOpen },
  { name: 'invite', run: benchInvite },
  { name: 'join', run: () => benchJoinAndFirstMessage() },
  { name: 'reconnect', run: () => benchReconnect() },
  { name: 'funnel', run: () => benchFunnelReadiness() },
];

/** An exported fixture inside a checkout must not inherit its parent's revision. */
function revision() {
  const cwd = join(import.meta.dir, '..');
  if (!existsSync(join(cwd, '.git'))) return null;
  const git = (...args: string[]) => Bun.spawnSync(['git', ...args], { cwd });
  const head = git('rev-parse', 'HEAD');
  const status = git('status', '--porcelain');
  if (head.exitCode || status.exitCode) return null;
  return { commit: head.stdout.toString().trim(), dirty: status.stdout.length > 0 };
}

async function main(): Promise<void> {
  const opts = parseArgs(process.argv.slice(2));
  const source = opts.json ? revision() : null;
  const selected = opts.scenario ? SCENARIOS.filter(s => s.name === opts.scenario) : SCENARIOS;
  if (selected.length === 0) {
    throw new Error(`unknown --scenario ${opts.scenario}; expected one of: ${SCENARIOS.map(s => s.name).join(', ')}`);
  }

  const api = startMockTailscaleApi(opts.apiRttMs);
  const restoreFetch = installFetchGuard(api.url);
  const samples: Record<string, number[]> = {};
  let totalErrors = 0;

  try {
    for (let run = 0; run < opts.runs; run += 1) {
      for (const scenario of selected) {
        try {
          const sample = await scenario.run(api);
          for (const [key, value] of Object.entries(sample.metrics)) {
            if (!Number.isFinite(value) || value < 0) throw new Error(`Invalid metric ${key}: ${value}`);
            (samples[key] ??= []).push(Number(value.toFixed(2)));
          }
        } catch (error) {
          totalErrors += 1;
          console.error(`[run ${run + 1}] scenario ${scenario.name} FAILED:`, error);
        }
      }
    }
  } finally {
    restoreFetch();
    api.stop();
  }

  const summary: Record<string, { median: number; p95: number; min: number; max: number; samples: number[] }> = {};
  for (const [key, values] of Object.entries(samples)) {
    const sorted = [...values].sort((a, b) => a - b);
    summary[key] = {
      median: Number(median(values).toFixed(2)),
      p95: Number(percentile(values, 0.95).toFixed(2)),
      min: sorted[0] ?? 0,
      max: sorted.at(-1) ?? 0,
      samples: values,
    };
  }

  const allValidated = totalErrors === 0 && Object.values(samples).every(series => series.length === opts.runs);
  const output = {
    date: new Date().toISOString(),
    source,
    options: opts,
    host: { platform: process.platform, arch: process.arch, cpus: cpus().length, bun: Bun.version },
    errors: totalErrors,
    validated: allValidated,
    magicDnsLookups,
    metrics: summary,
  };

  if (opts.json) {
    process.stdout.write(`${JSON.stringify(output, null, 2)}\n`);
  } else {
    console.log(`contacts-connect benchmark (${opts.runs} run(s), apiRttMs=${opts.apiRttMs}, errors=${totalErrors}, validated=${allValidated})`);
    console.log('| metric | median | min | max |');
    console.log('| --- | ---: | ---: | ---: |');
    for (const [key, stats] of Object.entries(summary)) {
      const unit = key.endsWith('Ms') ? ' ms' : '';
      console.log(`| ${key} | ${stats.median}${unit} | ${stats.min}${unit} | ${stats.max}${unit} |`);
    }
  }
  if (!allValidated) process.exitCode = 1;
}

await main();
