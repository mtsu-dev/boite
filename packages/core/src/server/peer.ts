/** What the peer address and Host of a socket say about who can read it. */
import type { ClientLink } from '@boite/contracts';
import { isTailnetAddress, isTailnetV6 } from '../group/addresses.ts';

/**
 * The name the client dialled, from its `Host` header. A tunnel or a reverse
 * proxy on this machine connects from 127.0.0.1 too, so the peer address says
 * nothing; the name it forwards is the public one.
 */
/** The name a `Host` header gives, lowercased, without its port or IPv6 brackets. */
export function hostName(header: string): string {
  return header.trim().toLowerCase().replace(/:\d+$/, '').replace(/^\[|\]$/g, '');
}

export function isLoopbackHost(header: string | null): boolean {
  if (header === null) return false;
  const name = hostName(header);
  return name === '127.0.0.1' || name === 'localhost' || name === '::1';
}

/** The peer address `Server.requestIP` gives, IPv4-mapped IPv6 included. */
export function isLoopbackAddress(address: string | null): boolean {
  if (address === null) return false;
  const bare = address.toLowerCase().replace(/^::ffff:/, '');
  return bare === '::1' || /^127\.\d+\.\d+\.\d+$/.test(bare);
}

/** Local process probes carry both a loopback peer and a loopback Host. */
export function localHealthProbe(address: string | null, headers: Headers): boolean {
  return isLoopbackAddress(address) && isLoopbackHost(headers.get('host'))
    && !['forwarded', 'x-forwarded-for', 'x-forwarded-host', 'x-forwarded-proto', 'x-forwarded-port', 'x-real-ip', 'tailscale-funnel-request', RELAYED_LINK_HEADER].some(name => headers.has(name));
}

/**
 * The header a member of the group sets when it carries a client's socket to
 * another member (`group/relay.ts`): the `ClientLink` of the hop from the client to
 * it, which the member at the end cannot see.
 */
export const RELAYED_LINK_HEADER = 'x-boite-relayed-link';

/** An address as `Server.requestIP`, `networkInterfaces` or `new URL` writes it: lowercased, without an IPv6 zone, an IPv4-mapped one as IPv4. */
function bareAddress(address: string): string {
  const bare = address.toLowerCase().replace(/%.*$/, '');
  // `new URL` writes an IPv4-mapped address in hex: `::ffff:c000:20a`.
  const hex = /^::ffff:([0-9a-f]{1,4}):([0-9a-f]{1,4})$/.exec(bare);
  if (hex === null) return bare.replace(/^::ffff:/, '');
  const [high, low] = [parseInt(hex[1]!, 16), parseInt(hex[2]!, 16)];
  return `${high >> 8}.${high & 255}.${low >> 8}.${low & 255}`;
}

/**
 * Whether a peer is at one of this machine's own addresses (`machineAddresses`,
 * read from its interfaces), so a process here dialled it: TCP answers such an
 * address inside this machine, and no other host completes the handshake. IPv6
 * link-local addresses are left out: one names a host only on its own link, and
 * the reply to another link's holder of the same address leaves this machine.
 */
function isMachineAddress(bare: string, machineAddresses: readonly string[]): boolean {
  return !/^fe[89ab][0-9a-f]:/.test(bare) && machineAddresses.some((own) => bareAddress(own) === bare);
}

/**
 * Whether the `Host` a forwarder at one of this machine's own addresses hands
 * over proves its client's hop: a name in `encryptedHosts`, but never loopback
 * or one of `machineAddresses`, even as the HTTPS public address. `hostName`
 * drops the port, so such an address also names a plain relay on another port
 * here, which carries it from a LAN client. The tailnet address, which the
 * caller leaves out of them, still proves: a client reaches it through
 * WireGuard only, or through a tailnet gateway the tailnet branch trusts as is.
 */
function provenHost(host: string | null, encryptedHosts: readonly string[], machineAddresses: readonly string[]): boolean {
  if (host === null || isLoopbackHost(host)) return false;
  const name = hostName(host);
  const bare = bareAddress(name);
  return encryptedHosts.includes(name) && !isLoopbackAddress(bare) && !machineAddresses.some((own) => bareAddress(own) === bare);
}

/** A page a browser loaded over HTTPS. The app's own came with it and says nothing of the way. */
function httpsPage(origin: string | null): boolean {
  return /^https:\/\/(?!tauri\.localhost$)/i.test(origin ?? '');
}

/**
 * Whether nobody between the client and this core can read the socket. The
 * core serves no TLS itself, so a peer on the LAN is plain HTTP. A Tailscale
 * peer comes through WireGuard, counted only while this machine is on a
 * tailnet: 100.64.0.0/10 is also a carrier's range. A loopback peer is this
 * machine: its own app, or a TLS terminator here (tailscale serve, a reverse
 * proxy, a tunnel) whose page was HTTPS, or a forwarder of a name in
 * `encryptedHosts`: this machine's tailnet address published by
 * `systemd-socket-proxyd`, or the HTTPS public address a proxy serves, which a
 * desktop app or another member dials without an HTTPS page of its own. A
 * socket another member relays counts only when its own hop was encrypted too
 * (`relayedLink`).
 *
 * A peer at one of this machine's own addresses (`machineAddresses`, all but
 * its tailnet one) is a forwarder here too, the proxy of a core that listens on
 * a private address only. It counts behind an HTTPS page, or with a `Host` that
 * `provenHost` accepts: a name, or the tailnet address, never loopback or an
 * address of this machine reached in plain, the public one included. A
 * container's gateway is not one of its own addresses.
 */
export function encryptedLink(address: string | null, host: string | null, origin: string | null, relayedLink: string | null = null, onTailnet = true, encryptedHosts: readonly string[] = [], machineAddresses: readonly string[] = []): boolean {
  if (address === null || (relayedLink !== null && relayedLink !== 'encrypted')) return false;
  const https = httpsPage(origin);
  if (isLoopbackAddress(address)) return isLoopbackHost(host) || https || (host !== null && encryptedHosts.includes(hostName(host)));
  const bare = bareAddress(address);
  if (onTailnet && (isTailnetAddress(bare) || isTailnetV6(bare))) return true;
  return isMachineAddress(bare, machineAddresses) && (https || provenHost(host, encryptedHosts, machineAddresses));
}

/** RFC 1918, link-local, unique local, loopback and the shared range a tailnet hands out. */
function isPrivateAddress(bare: string): boolean {
  return isLoopbackAddress(bare) || isTailnetAddress(bare)
    || /^(10\.|192\.168\.|169\.254\.|172\.(1[6-9]|2\d|3[01])\.)[\d.]+$/.test(bare)
    || /^(f[cd][0-9a-f]{2}|fe[89ab][0-9a-f]):/.test(bare);
}

/** A name no public DNS answers: a bare machine name, or one a home router, mDNS or a tailnet gives. */
function isLocalName(name: string): boolean {
  return /^[a-z0-9_-]+$/.test(name) || /\.(local|lan|home|internal|localdomain|localhost|home\.arpa|ts\.net)$/.test(name);
}

/**
 * What a socket's hop is worth for a key. In plain, a key still travels inside
 * a private network: the peer is there, and so is the name the client dialled,
 * or it opened a page over HTTPS and only the way from its proxy is plain.
 * Both are asked, since a container's gateway dials for a client of the
 * internet too. So are the page and the clients the proxy speaks for
 * (`forwardedFor`): it may ask for the core by a name of its own. That name may
 * be a loopback one, which then proves nothing. Nor does any name behind a page
 * opened in plain, the HTTPS public address included, unless that page is at
 * the tailnet address. Takes the parameters of `encryptedLink`.
 */
export function linkOf(address: string | null, host: string | null, origin: string | null, relayedLink: string | null = null, onTailnet = true, encryptedHosts: readonly string[] = [], machineAddresses: readonly string[] = [], forwardedFor: string | null = null): ClientLink {
  if (address === null || (relayedLink !== null && relayedLink !== 'encrypted' && relayedLink !== 'private')) return 'plain';
  const clients = (forwardedFor ?? '').split(',').map((client) => client.trim()).filter((client) => client !== '');
  const page = origin?.toLowerCase().startsWith('http://') ? origin.slice(7) : null;
  const plainPage = page !== null && !isLoopbackHost(page) && hostName(page) !== 'tauri.localhost' ? hostName(page) : null;
  const proves = isLoopbackHost(host) ? clients.length === 0 && plainPage === null : plainPage === null || (isTailnetAddress(plainPage) && encryptedHosts.includes(plainPage));
  const encrypted = encryptedLink(address, proves ? host : null, origin, null, onTailnet, encryptedHosts, machineAddresses);
  if (encrypted) return relayedLink === 'private' ? 'private' : 'encrypted';
  if (!isPrivateAddress(bareAddress(address))) return 'plain';
  if (httpsPage(origin)) return 'private';
  const near = (dialled: string): boolean => isPrivateAddress(bareAddress(hostName(dialled))) || isLocalName(hostName(dialled));
  return near(host ?? '') && (page === null || near(page))
    && clients.every((client) => isPrivateAddress(bareAddress(client))) ? 'private' : 'plain';
}
