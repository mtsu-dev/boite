/** What the peer address and Host of a socket say about who can read it. */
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
 * another member (`group/relay.ts`): `encrypted` or `plain`, for the hop from
 * the client to it, which the member at the end cannot see.
 */
export const RELAYED_LINK_HEADER = 'x-boite-relayed-link';

/** An address as `Server.requestIP` or `networkInterfaces` writes it: lowercased, without the IPv4-mapped prefix or an IPv6 zone. */
function bareAddress(address: string): string {
  return address.toLowerCase().replace(/%.*$/, '').replace(/^::ffff:/, '');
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
 * A peer at one of this machine's own addresses is a forwarder here too, the
 * proxy of a core that listens on a private address only, and counts on the
 * same proof minus a loopback `Host`: an HTTPS page, or a name in
 * `encryptedHosts`. Never its own address as `Host`, which a plain relay here
 * forwards from a LAN client as well; a container's gateway is not its own.
 */
export function encryptedLink(address: string | null, host: string | null, origin: string | null, relayedLink: string | null = null, onTailnet = true, encryptedHosts: readonly string[] = [], machineAddresses: readonly string[] = []): boolean {
  if (address === null || (relayedLink !== null && relayedLink !== 'encrypted')) return false;
  const forwarded = (origin?.toLowerCase().startsWith('https://') ?? false) || (host !== null && encryptedHosts.includes(hostName(host)));
  if (isLoopbackAddress(address)) return isLoopbackHost(host) || forwarded;
  const bare = bareAddress(address);
  if (onTailnet && (isTailnetAddress(bare) || isTailnetV6(bare))) return true;
  return forwarded && isMachineAddress(bare, machineAddresses);
}
