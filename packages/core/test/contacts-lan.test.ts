/*
 * Contacts on one private local network (`contacts/lan.ts`): the version 2
 * link and its checks, the private listener that answers the contact routes
 * alone, and two cores linked by a local network invitation.
 */
import { afterEach, expect, spyOn, test } from 'bun:test';
import { createHash, generateKeyPairSync } from 'node:crypto';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir, type NetworkInterfaceInfo } from 'node:os';
import { join } from 'node:path';
import { FirewallAccess } from '../src/firewall.ts';
import { LanGate } from '../src/group/lan.ts';
import { newToken } from '../src/ids.ts';
import { contactUrl, decodeInvite, encodeInvite, INVITE_PREFIX, type Invitation } from '../src/contacts/invite.ts';
import { CONTACT_JOIN_ROUTE } from '../src/contacts/join.ts';
import { CONTACT_LAN_ROUTES, checkLanReach, lanOrigin, lanRequestAllowed, lanSeen, onPrivateLan } from '../src/contacts/lan.ts';
import { CONTACT_LINK_ROUTE } from '../src/contacts/link-hello.ts';
import { announcedOrigin, repairedOrigin } from '../src/contacts/origin.ts';
import { ROUTE } from '../src/coordination-wire.ts';
import { policedRoutes } from '../src/coordination-group.ts';
import { askContact, askMember } from '../src/coordination-bridge.ts';
import { PeerBusy, PeerHeld } from '../src/coordination-wire.ts';
import { extraNetwork } from '../src/server/extra-listeners.ts';
import { removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';
import { rejection, thrown } from './settle.ts';

const cores: TestCore[] = [];
const dirs: string[] = [];
const seen = { ...lanSeen };
afterEach(async () => {
  Object.assign(lanSeen, seen);
  for (const core of cores.splice(0)) await core.stop();
  for (const dir of dirs.splice(0)) await removeDir(dir);
});

const v4 = (address: string, netmask = '255.255.255.0', internal = false) => ({ address, family: 'IPv4', internal, netmask, mac: '00:00:00:00:00:00', cidr: null }) as NetworkInterfaceInfo;
/** A laptop on a home Wi-Fi, beside Docker's bridge and Tailscale. */
const HOME = { lo: [v4('127.0.0.1', '255.0.0.0', true)], wlan0: [v4('192.168.1.42')], docker0: [v4('172.17.0.1', '255.255.0.0')], tailscale0: [v4('100.101.102.103', '255.192.0.0')] };

function invitation(overrides: Partial<Invitation> = {}): Invitation {
  const publicKey = generateKeyPairSync('ed25519').publicKey.export({ type: 'spki', format: 'pem' }).toString();
  const box = generateKeyPairSync('x25519').publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64url');
  return { coreId: createHash('sha256').update(publicKey).digest('hex'), publicKey, box, machine: 'Studio', url: 'http://192.168.1.20:4317', token: newToken(), share: null, expiresAt: Date.now() + 3_600_000, lan: true, ...overrides };
}
const fields = (link: string) => JSON.parse(Buffer.from(link.slice(INVITE_PREFIX.length), 'base64url').toString('utf8')) as Record<string, unknown>;
const wire = (raw: Record<string, unknown>): string => `${INVITE_PREFIX}${Buffer.from(JSON.stringify(raw)).toString('base64url')}`;

test('a local network origin is plain HTTP to a private address with its port, never a name, and the old origin rule is unchanged', () => {
  for (const ok of ['http://192.168.1.20:4317', 'http://10.0.0.5:7000', 'http://172.16.4.9:7000', 'http://127.0.0.1:7000']) expect(lanOrigin(ok, 'link.url')).toBe(ok);
  for (const bad of ['http://desk.local:4317', 'https://192.168.1.20:4317', 'http://203.0.113.9:4317', 'http://100.101.102.103:4317', 'http://192.168.1.20', 'http://[fd00::1]:4317', 'http://172.32.0.1:4317', 'ftp://192.168.1.20:21']) {
    expect(() => lanOrigin(bad, 'link.url')).toThrow('link.url: expected http to a private IPv4 address');
  }
  expect(() => lanOrigin('http://192.168.1.20:4317/contacts', 'link.url')).toThrow('expected an origin without credentials, path');
  // Every road a tailnet or Funnel link takes still refuses a private address.
  expect(() => contactUrl('http://192.168.1.20:4317', 'link.url')).toThrow('link.url: expected https, or http to a tailnet name');
});

test('a local network link is version 2, which a version 1 core refuses, and a tailnet link stays version 1', () => {
  const invite = invitation();
  const link = encodeInvite(invite);
  expect(fields(link)).toMatchObject({ v: 2, n: 'lan', u: 'http://192.168.1.20:4317', s: null });
  expect(decodeInvite(link)).toEqual(invite);
  const tailnet = invitation({ url: 'http://studio.tail1234.ts.net:4317', lan: undefined });
  const plain = fields(encodeInvite(tailnet));
  expect(plain.v).toBe(1);
  expect('n' in plain).toBe(false);
  expect(decodeInvite(encodeInvite(tailnet)).lan).toBeUndefined();
  const raw = fields(link);
  const cases: [string, string][] = [
    [wire({ ...raw, u: 'http://studio.tail1234.ts.net:4317' }), 'link.url: expected http to a private IPv4 address'],
    [wire({ ...raw, u: 'https://studio.tail1234.ts.net:8443' }), 'link.url: expected http to a private IPv4 address'],
    [wire({ ...raw, u: 'http://198.51.100.7:4317' }), 'link.url: expected http to a private IPv4 address'],
    [wire({ ...raw, s: 'https://login.tailscale.com/admin/invite/abc123' }), 'link.share: expected null in a local network invitation'],
    [wire({ ...raw, n: 'internet' }), "link.n: expected 'lan' in a version 2 invitation only"],
    // A version 1 link never names a private address, with or without the marker.
    [wire({ ...raw, v: 1, n: undefined }), 'link.url: expected https, or http to a tailnet name'],
  ];
  for (const [value, message] of cases) expect(() => decodeInvite(value)).toThrow(message);
});

test('a private address is dialed only inside one of this machine\'s own private networks', () => {
  expect(onPrivateLan('192.168.1.20', HOME, null)).toBe(true);
  expect(onPrivateLan('192.168.2.20', HOME, null)).toBe(false);
  expect(onPrivateLan('10.0.0.5', HOME, null)).toBe(false);
  // Docker's bridge leads to containers, never to another owner's machine.
  expect(onPrivateLan('172.17.0.5', HOME, null)).toBe(false);
  // A mask wider than /8 is no home network: nothing past the private range is taken in.
  expect(onPrivateLan('192.168.9.9', { eth0: [v4('192.168.1.42', '128.0.0.0')] }, null)).toBe(false);
  expect(onPrivateLan('203.0.113.9', { eth0: [v4('192.168.1.42', '0.0.0.0')] }, null)).toBe(false);
  lanSeen.interfaces = () => HOME;
  lanSeen.sys = null;
  checkLanReach('http://192.168.1.20:4317', 'contact.url');
  expect(() => checkLanReach('http://10.9.0.2:4317', 'contact.url')).toThrow('contact.url: 10.9.0.2 is on a private network this machine is not on now');
  // Not a local network origin: not this rule's.
  checkLanReach('http://100.101.102.103:4317', 'contact.url');
});

test('a local network listener answers the contact routes alone, from private addresses only', () => {
  expect([...CONTACT_LAN_ROUTES].sort()).toEqual([CONTACT_JOIN_ROUTE, CONTACT_LINK_ROUTE, ROUTE].sort());
  for (const route of CONTACT_LAN_ROUTES) {
    expect(lanRequestAllowed(route, '192.168.1.20')).toBe(true);
    expect(lanRequestAllowed(route, '::ffff:10.0.0.7')).toBe(true);
    // A port forwarded by the router hands over the internet's addresses.
    expect(lanRequestAllowed(route, '203.0.113.9')).toBe(false);
    expect(lanRequestAllowed(route, '100.101.102.103')).toBe(false);
    expect(lanRequestAllowed(route, null)).toBe(false);
  }
  for (const path of ['/', '/rpc', '/health', '/api/pair', '/coordination/contact', '/hooks/agent/x']) expect(lanRequestAllowed(path, '192.168.1.20')).toBe(false);
});

test('contact listeners open only where policy and the bind allow, and a group sharing the address opens it fully without a new bind', () => {
  const run = (options: { host?: string; enabled?: boolean; off?: string[] }) => {
    const opened: { host: string; contactsOnly: () => boolean; stopped: boolean }[] = [];
    const network = extraNetwork({
      host: options.host ?? '127.0.0.1', port: 7000, enabled: options.enabled ?? true,
      policy: { networkOff: (item) => (options.off ?? []).includes(item) },
      serve: (host, _port, contactsOnly = () => false) => { const entry = { host, contactsOnly, stopped: false }; opened.push(entry); return { stop: () => { entry.stopped = true; } }; },
      log: () => undefined, stopping: () => false,
    });
    return { network, opened };
  };
  const { network, opened } = run({});
  expect(network.also({ tailnet: null, lan: [], contacts: ['192.168.1.20'] })).toEqual({ tailnet: false, lan: [], contacts: ['192.168.1.20'] });
  expect(opened.map(entry => [entry.host, entry.contactsOnly()])).toEqual([['192.168.1.20', true]]);
  // The group wants the same address: one listener, now open to the group's clients too.
  expect(network.also({ tailnet: null, lan: ['192.168.1.20'], contacts: ['192.168.1.20'] }).contacts).toEqual(['192.168.1.20']);
  expect(opened).toHaveLength(1);
  expect(opened[0]!.contactsOnly()).toBe(false);
  network.also({ tailnet: null, lan: [], contacts: ['192.168.1.20'] });
  expect(opened[0]!.contactsOnly()).toBe(true);
  network.also({ tailnet: null, lan: [], contacts: [] });
  expect(opened[0]!.stopped).toBe(true);
  for (const off of [['lan'], ['contacts']]) {
    const blocked = run({ off });
    expect(blocked.network.contactsLanAllowed?.()).toBe(false);
    expect(blocked.network.also({ tailnet: null, lan: [], contacts: ['192.168.1.20'] }).contacts).toEqual([]);
    expect(blocked.opened).toHaveLength(0);
  }
  // Without groups the contacts still have their own: the policy names each.
  expect(run({ off: ['groups'] }).network.contactsLanAllowed?.()).toBe(true);
  // `--host` or a test core: nothing beside the main listener.
  expect(run({ enabled: false }).network.also({ tailnet: null, lan: [], contacts: ['192.168.1.20'] }).contacts).toEqual([]);
  // Bound everywhere, the main listener answers there already.
  const everywhere = run({ host: '0.0.0.0' });
  expect(everywhere.network.also({ tailnet: null, lan: [], contacts: ['192.168.1.20'] }).contacts).toEqual(['192.168.1.20']);
  expect(everywhere.opened).toHaveLength(0);
});

/** A test core on HOME whose network sink records pretend listeners. */
async function lanHost(options: { policy?: object; interfaces?: NodeJS.Dict<NetworkInterfaceInfo[]> } = {}) {
  const dir = mkdtempSync(join(tmpdir(), 'boite-contacts-lan-'));
  dirs.push(dir);
  const policyFile = join(dir, 'policy.json');
  if (options.policy) writeFileSync(policyFile, JSON.stringify(options.policy));
  const harness = await startTestCore({ policyFile });
  cores.push(harness);
  const { core } = harness;
  const listening = new Map<string, () => boolean>();
  let binds = 0;
  core.network = extraNetwork({
    host: '127.0.0.1', port: harness.server.port, enabled: true, policy: core.policy,
    serve: (host, _port, contactsOnly = () => false) => { binds += 1; listening.set(host, contactsOnly); return { stop: () => { listening.delete(host); } }; },
    log: () => undefined, stopping: () => false,
  });
  core.group.lan = new LanGate(new FirewallAccess(core, { commands: null }), core.group.lan.changed);
  core.group.lan.interfaces = () => options.interfaces ?? HOME;
  core.group.lan.sys = null;
  core.group.lan.every = () => () => undefined;
  return { harness, core, listening, policyFile, binds: () => binds, port: harness.server.port };
}

test('a local network invitation opens a contact-routes-only listener on the private address and closes it once cancelled', async () => {
  const { core, harness, listening, binds, port } = await lanHost();
  const client = await harness.connect();
  // Nothing listens before an invitation, and the page says what one would name.
  expect([...listening.keys()]).toEqual([]);
  expect((await client.call('contacts.get', {})).lan).toEqual({ url: `http://192.168.1.42:${port}`, blocked: null });
  // A tailnet invitation opens no private listener of its own.
  core.contacts.selfUrl = async () => harness.url;
  expect((await client.call('contacts.invite', { share: false })).via).toBe('tailnet');
  expect(core.contacts.wantsLan()).toBe(false);
  expect([...listening.keys()]).toEqual([]);
  expect(await client.call('contacts.cancelInvites', {})).toEqual({ cancelled: 1 });
  const invite = await client.call('contacts.invite', { lan: true });
  expect(invite.via).toBe('lan');
  expect(invite.share).toEqual({ status: 'none' });
  expect(fields(invite.link)).toMatchObject({ v: 2, n: 'lan', u: `http://192.168.1.42:${port}`, s: null });
  expect([...listening.keys()]).toEqual(['192.168.1.42']);
  expect(listening.get('192.168.1.42')!()).toBe(true);
  expect(core.contacts.wantsLan()).toBe(true);
  // The group wants the address too: the same listener serves it fully, and the contact routes on it stay.
  await core.group.create('Home');
  expect(listening.get('192.168.1.42')!()).toBe(false);
  await core.group.leave();
  expect(listening.get('192.168.1.42')!()).toBe(true);
  expect(binds()).toBe(1);
  expect(await client.call('contacts.cancelInvites', {})).toEqual({ cancelled: 1 });
  expect(core.contacts.wantsLan()).toBe(false);
  expect([...listening.keys()]).toEqual([]);
  expect(await thrown(client.call('contacts.invite', { lan: true, internet: true }))).toThrow('lan: expected false with internet');
}, 30000);

test('a standalone core rechecks its private listener when policy or the owner switch changes', async () => {
  const { core, harness, listening, policyFile } = await lanHost();
  const client = await harness.connect();
  await client.call('contacts.invite', { lan: true });
  expect(listening.size).toBe(1);
  writeFileSync(policyFile, JSON.stringify({ network: { lan: false } }));
  core.policy.reload();
  expect(listening.size).toBe(0);
  writeFileSync(policyFile, '{}');
  core.policy.reload();
  expect(listening.size).toBe(1);
  await client.call('settings.set', { contacts: false });
  expect(listening.size).toBe(0);
  await client.call('settings.set', { contacts: true });
  expect(listening.size).toBe(1);
  expect(core.contacts.liveInvites()).toHaveLength(1);
}, 30000);

test('policy network.lan false and a machine with no private network refuse a local network invitation with the reason', async () => {
  const locked = await lanHost({ policy: { network: { lan: false } } });
  const client = await locked.harness.connect();
  expect((await client.call('contacts.get', {})).lan).toEqual({ url: null, blocked: 'policy' });
  expect((await rejection(client.call('contacts.invite', { lan: true }))).reason).toMatchObject({
    rpc: { data: { policy: 'network.lan', file: locked.policyFile } },
  });
  expect([...locked.listening.keys()]).toEqual([]);
  expect(locked.core.contacts.liveInvites()).toHaveLength(0);
  const away = await lanHost({ interfaces: { lo: HOME.lo, tailscale0: HOME.tailscale0, docker0: HOME.docker0 } });
  const awayClient = await away.harness.connect();
  expect((await awayClient.call('contacts.get', {})).lan).toEqual({ url: null, blocked: 'none' });
  expect(await thrown(awayClient.call('contacts.invite', { lan: true }))).toThrow('this machine has no private local network address');
  expect(away.core.contacts.liveInvites()).toHaveLength(0);
  expect(away.core.contacts.wantsLan()).toBe(false);
}, 30000);

/** Two cores linked by a local network invitation over loopback: the host's private origin is its loopback URL. */
async function linkedOnLan() {
  const host = await startTestCore();
  const guest = await startTestCore();
  cores.push(host, guest);
  host.core.contacts.lanUrl = async () => host.url;
  const hostClient = await host.connect();
  const guestClient = await guest.connect();
  const hostId = host.core.coordination.card().coreId;
  const guestId = guest.core.coordination.card().coreId;
  return { host, guest, hostClient, guestClient, hostId, guestId };
}

test('two owners link with a local network invitation: both keep it, the link holds, and removing closes the private listener', async () => {
  const { host, guest, hostClient, guestClient, hostId, guestId } = await linkedOnLan();
  const invite = await hostClient.call('contacts.invite', { lan: true });
  expect(invite.via).toBe('lan');
  const joined = await guestClient.call('contacts.join', { link: invite.link });
  expect(joined).toMatchObject({ coreId: hostId, role: 'guest', url: host.url, lan: true });
  await waitFor(() => host.core.contacts.linked(guestId));
  expect(host.core.contacts.find(guestId)).toMatchObject({ role: 'host', lan: true });
  expect(host.core.contacts.wantsLan()).toBe(true);
  // The invitation is spent, the hosted local network contact keeps the listener wanted.
  expect(host.core.contacts.liveInvites()).toHaveLength(0);
  await waitFor(() => guest.core.contacts.linkOf(hostId) === 'connected');
  expect((await hostClient.call('contacts.get', {})).contacts[0]).toMatchObject({ lan: true, link: 'connected' });
  await hostClient.call('contacts.remove', { coreId: guestId });
  expect(host.core.contacts.wantsLan()).toBe(false);
}, 30000);

test('LAN policy covers joining, repairs, active links and retries on both ends', async () => {
  const host = await lanHost(), guest = await lanHost();
  const hc = await host.harness.connect(), gc = await guest.harness.connect();
  host.core.contacts.lanUrl = async () => host.harness.url;
  const hostId = host.core.coordination.card().coreId;
  const guestId = guest.core.coordination.card().coreId;
  const invite = await hc.call('contacts.invite', { lan: true });
  const allow = (side: typeof guest, lan: boolean) => {
    writeFileSync(side.policyFile, JSON.stringify({ network: { lan } }));
    side.core.policy.reload();
  };
  allow(guest, false);
  const blocked = { rpc: { data: { policy: 'network.lan', file: guest.policyFile } } };
  expect((await rejection(gc.call('contacts.join', { link: invite.link }))).reason).toMatchObject(blocked);
  expect(host.core.contacts.liveInvites()).toHaveLength(1);
  allow(guest, true);
  // This fixture reaches the main listener even after the private listener stops.
  allow(host, false);
  expect(await thrown(gc.call('contacts.join', { link: invite.link }))).toThrow('network.lan');
  expect(host.core.contacts.liveInvites()).toHaveLength(1);
  allow(host, true);
  await gc.call('contacts.join', { link: invite.link });
  const connected = () => guest.core.contacts.linkOf(hostId) === 'connected' && host.core.contacts.linked(guestId);
  await waitFor(connected);
  allow(guest, false);
  expect(guest.core.contacts.linked(hostId)).toBe(false);
  guest.core.contacts.dial(guest.core.contacts.find(hostId)!);
  expect(guest.core.contacts.linkOf(hostId)).toBe('offline');
  expect(guest.core.contacts.links.dialing(hostId)).toBeUndefined();
  const peer = guest.core.contacts.peers().find(entry => entry.coreId === hostId)!;
  expect((await rejection(guest.core.coordination.request(peer, 'directory', {}))).reason).toMatchObject(blocked.rpc);
  // A member's advertised routes can outlive a policy change. Keep the tailnet route usable.
  const local = 'http://192.168.1.30:4317';
  const tailnet = 'http://100.64.0.2:4317';
  const routes = spyOn(guest.core.group, 'routes').mockReturnValue([local, tailnet]);
  try {
    expect(policedRoutes(guest.core, peer, 'contact.message')).toEqual([tailnet]);
    expect(() => policedRoutes(guest.core, peer, 'contact.message', local)).toThrow('network.lan');
    expect(policedRoutes(guest.core, peer, 'contact.message', tailnet)).toEqual([tailnet]);
    routes.mockReturnValue([local]);
    const filtered = policedRoutes(guest.core, peer, 'contact.message')!;
    expect(filtered).toEqual([]);
    const attempts: (string | null)[] = [];
    const send = async (url: string | null) => { attempts.push(url); return 'sent'; };
    expect(await askMember(filtered, () => true, send)).toBe('sent');
    expect(attempts).toEqual([null]);
    expect(await thrown(askMember(filtered, () => false, send))).toThrow('peer unreachable');
    expect(attempts).toEqual([null]);
  } finally { routes.mockRestore(); }
  lanSeen.interfaces = () => HOME;
  lanSeen.sys = null;
  const repair = gc.call('contacts.update', { coreId: hostId, url: 'http://192.168.1.30:4317' });
  expect((await rejection(repair)).reason).toMatchObject(blocked);
  expect(guest.core.contacts.find(hostId)?.url).toBe(host.harness.url);
  allow(guest, true);
  await waitFor(connected);
  allow(host, false);
  expect(host.core.contacts.linked(guestId)).toBe(false);
  allow(host, true);
  await waitFor(connected);
}, 30000);

test('a local network link to a network this machine is not on is refused before any dial, and the invitation stays unspent', async () => {
  const { host, guestClient, hostClient } = await linkedOnLan();
  host.core.contacts.lanUrl = async () => `http://10.123.45.6:${host.server.port}`;
  const invite = await hostClient.call('contacts.invite', { lan: true });
  lanSeen.interfaces = () => HOME;
  lanSeen.sys = null;
  expect(await thrown(guestClient.call('contacts.join', { link: invite.link }))).toThrow('10.123.45.6 is on a private network this machine is not on now');
  expect(host.core.contacts.liveInvites()).toHaveLength(1);
}, 30000);

test('a local network guest follows its host\'s private address on the sync, and no other guest is moved onto one', async () => {
  const origin = { url: 'http://studio.tail1234.ts.net:4317', lan: 'http://192.168.1.30:4317' };
  expect(announcedOrigin('http://192.168.1.20:4317', origin, true)).toBe('http://192.168.1.30:4317');
  // A tailnet guest takes the tailnet origin; a private one offered on its road is refused.
  expect(announcedOrigin('http://studio.tail1234.ts.net:4317', origin)).toBe('http://studio.tail1234.ts.net:4317');
  expect(announcedOrigin('http://studio.tail1234.ts.net:4317', { url: 'http://192.168.1.30:4317' })).toBeUndefined();
  expect(announcedOrigin('http://192.168.1.20:4317', { lan: 'http://studio.local:4317' }, true)).toBeUndefined();
  lanSeen.interfaces = () => HOME;
  lanSeen.sys = null;
  expect(await repairedOrigin('guest', 'http://192.168.1.30:4317', true)).toEqual({ url: 'http://192.168.1.30:4317', lan: true });
  // Back to Tailscale by the owner's hand: the contact leaves the local network.
  expect(await repairedOrigin('guest', 'http://100.101.102.103:4317', true)).toEqual({ url: 'http://100.101.102.103:4317', lan: false });
  expect(await thrown(repairedOrigin('guest', 'http://192.168.1.30:4317'))).toThrow('url: expected https, or http to a tailnet name');
  expect(await thrown(repairedOrigin('guest', 'http://192.168.7.30:4317', true))).toThrow('192.168.7.30 is on a private network this machine is not on now');
});

test('a handover hold keeps its type through the member routes and the owner app relay', async () => {
  const relayed: (string | null)[] = [];
  const held = (url: string | null) => { relayed.push(url); return Promise.reject(new PeerHeld()); };
  expect(await thrown(askMember(['http://a', 'http://b'], () => true, held))).toThrow(PeerHeld);
  // A signed hold on a direct route is not spent again through the relay.
  expect(relayed).toEqual(['http://a']);
  const viaRelay = (url: string | null) => Promise.reject(url ? new Error('down') : new PeerHeld());
  expect(await thrown(askMember(['http://a'], () => true, viaRelay))).toThrow(PeerHeld);
  // A contact that dials its host hears the hold on its link and does not ask the address again.
  const asked: (string | null)[] = [];
  const overLink = (url: string | null) => { asked.push(url); return Promise.reject(url ? new Error('down') : new PeerHeld()); };
  expect(await thrown(askContact({ name: 'Host', url: 'http://h' }, true, true, overLink))).toThrow(PeerHeld);
  expect(asked).toEqual([null]);
  const busy = (url: string | null) => { asked.push(url); return Promise.reject(url ? new Error('down') : new PeerBusy(1000)); };
  expect(await thrown(askContact({ name: 'Host', url: 'http://h' }, true, true, busy))).toThrow(PeerBusy);
  expect(asked).toEqual([null, null]);
  // A member that says the minute is spent says it for all its addresses: none of them, nor the relay, is asked again.
  const spent: (string | null)[] = [];
  const over = (url: string | null) => { spent.push(url); return Promise.reject(url === 'http://down' ? new Error('down') : new PeerBusy(1000)); };
  expect(await thrown(askMember(['http://a', 'http://b', 'http://c'], () => true, over))).toThrow(PeerBusy);
  expect(spent).toEqual(['http://a']);
  // Heard on a second address only, it is kept over the first one's failure.
  spent.length = 0;
  expect(await thrown(askMember(['http://down', 'http://b'], () => true, over))).toThrow(PeerBusy);
  expect(spent).toEqual(['http://down', 'http://b']);
});
