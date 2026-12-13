/*
 * Contacts on one private local network, for two owners on the same Wi-Fi or
 * wired network when neither path through Tailscale suits them.
 *
 * Opt-in on both sides: the owner asks for a local network invitation, which
 * is a version 2 link (`invite.ts`) an older core refuses, and only a guest
 * that joined with one ever dials a private address. The host listens on its
 * private addresses (RFC 1918, physical adapters, the gate of `group/lan.ts`)
 * with a listener that answers the three contact routes and nothing else,
 * from private addresses only, and only while it has a local network
 * invitation out or hosts a contact that joined with one. Every join, hello
 * and request stays signed and sealed as on the tailnet; the network only
 * carries them, in the clear, so it sees which two cores talk and when.
 *
 * The guest dials a private address only inside one of its own private
 * networks: away from it (a laptop on another Wi-Fi) the address may lead to
 * another machine, so nothing is sent until it is back.
 */
import { networkInterfaces, type NetworkInterfaceInfo } from 'node:os';
import type { ContactLanState } from '@boite/contracts';
import { invalidParams, unavailable } from '../errors.ts';
import { privateLanSubnets, privateV4, type SysNet } from '../server/lan.ts';

/** The link version that carries a local network origin: a core that knows only version 1 refuses it. */
export const LAN_INVITE_VERSION = 2;
/** The routes a local network listener answers: the ones a contact dials, as on Funnel. */
export const CONTACT_LAN_ROUTES: ReadonlySet<string> = new Set(['/contacts/join', '/coordination/contact/link', '/agent-messages']);

/** This machine's adapters, read at each check. Tests give their own. */
export const lanSeen: { interfaces: () => NodeJS.Dict<NetworkInterfaceInfo[]>; sys: SysNet | null | undefined } = {
  interfaces: () => networkInterfaces(),
  sys: undefined,
};

const LAN_ORIGIN = 'expected http to a private IPv4 address (10/8, 172.16/12, 192.168/16) with its port';

function loopback(host: string): boolean {
  return host === '127.0.0.1';
}

/** A plain HTTP origin to a private IPv4 address: what only a local network invitation may name. */
export function isLanOrigin(origin: string): boolean {
  try {
    const url = new URL(origin);
    return url.protocol === 'http:' && privateV4(url.hostname);
  } catch {
    return false;
  }
}

/**
 * The origin a local network invitation names: plain HTTP to a private IPv4
 * address written as numbers, with its port, or numeric loopback (the
 * machine itself, as `contactUrl` allows). Never a name, which the network's
 * resolver could point anywhere, never IPv6, HTTPS or a public address.
 */
export function lanOrigin(raw: unknown, field: string): string {
  let url: URL;
  try { url = new URL(typeof raw === 'string' && raw.length <= 2048 ? raw : ''); } catch {
    throw invalidParams(`${field}: ${LAN_ORIGIN}`, { field });
  }
  if (url.username || url.password || url.search || url.hash || url.pathname !== '/') throw invalidParams(`${field}: expected an origin without credentials, path, query or fragment`, { field });
  const host = url.hostname;
  if (url.protocol !== 'http:' || !url.port || !(privateV4(host) || loopback(host))) throw invalidParams(`${field}: ${LAN_ORIGIN}`, { field });
  return url.origin;
}

function v4(address: string): number | null {
  const parts = address.split('.');
  if (parts.length !== 4 || parts.some(part => !/^\d{1,3}$/.test(part) || Number(part) > 255)) return null;
  return parts.reduce((sum, part) => (sum * 256) + Number(part), 0);
}

/** Whether `host` sits inside one of this machine's private networks, by each adapter's own netmask. */
export function onPrivateLan(host: string, interfaces: NodeJS.Dict<NetworkInterfaceInfo[]> = lanSeen.interfaces(), sys: SysNet | null | undefined = lanSeen.sys): boolean {
  const target = v4(host);
  if (target === null || !privateV4(host)) return false;
  return privateLanSubnets(interfaces, sys).some(({ address, netmask }) => {
    const own = v4(address);
    const mask = v4(netmask);
    // A mask wider than /8 would take in other private ranges: never a home or office network.
    if (own === null || mask === null || mask < 0xff000000) return false;
    // Unsigned: `&` on numbers past 2^31 gives negative ones.
    return ((own & mask) >>> 0) === ((target & mask) >>> 0);
  });
}

/**
 * Refused unless a local network origin is reachable from here now: its
 * address is inside one of this machine's private networks. Any other origin
 * passes: it is not this rule's.
 */
export function checkLanReach(origin: string, field: string): void {
  const host = new URL(origin).hostname;
  if (!privateV4(host) || onPrivateLan(host)) return;
  throw unavailable(`${field}: ${host} is on a private network this machine is not on now; connect it to the same Wi-Fi or wired network as the other machine, then try again`);
}

/** A request on a local network listener: a contact route, from a private address. */
export function lanRequestAllowed(pathname: string, address: string | null): boolean {
  if (!CONTACT_LAN_ROUTES.has(pathname) || address === null) return false;
  const bare = address.startsWith('::ffff:') ? address.slice(7) : address;
  return privateV4(bare);
}

/** Why no local network invitation can be made, in words for `contacts.invite`. */
export function lanRefusal(blocked: NonNullable<ContactLanState['blocked']>): string {
  switch (blocked) {
    case 'policy': return 'contacts.invite: the admin policy keeps this machine off the local network (network.lan)';
    case 'bound': return 'contacts.invite: this Boite answers only on the address it was started on; start it without --host to invite on the local network';
    case 'firewall': return 'contacts.invite: Windows keeps the local network closed; allow Boite on private networks, or mark this network private in Windows settings, then invite again';
    case 'none': return 'contacts.invite: this machine has no private local network address (Wi-Fi or Ethernet at home or in an office); connect it to one, then invite again';
  }
}
