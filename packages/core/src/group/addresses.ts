/*
 * Where the other members of a group reach this core.
 *
 * Tailscale is the expected network: every machine of a tailnet has a stable
 * address in 100.64.0.0/10 and, with MagicDNS, a name that follows it. Both
 * are read without the Tailscale CLI, which is not on every PATH and needs no
 * process here: the address is on Tailscale's own network interface, and the
 * name is the PTR record Tailscale's resolver at 100.100.100.100 answers for
 * it, which that interface routes to the local daemon. The question goes out
 * as one datagram (`magic-dns.ts`): the system resolver answers a machine's
 * own address with its bare host name. A machine with no tailnet falls back
 * to its LAN address, as a pairing link does.
 *
 * The name is for other cores, whose requests are sealed to this machine's
 * key: a name that resolved elsewhere would reach a machine that reads
 * nothing. Clients are not given a name over plain HTTP (`ownAddress`,
 * `usableAddresses` in the UI), a MagicDNS one included: on a machine that
 * does not accept Tailscale's DNS, the LAN's resolver answers `*.ts.net`,
 * while a 100.x address is routed through Tailscale whatever the LAN says.
 */

import { networkInterfaces, type NetworkInterfaceInfo } from 'node:os';
import { lanAddress } from '../server/lan.ts';
import { ADDRESSES_MAX } from './roster.ts';

/** Tailscale's resolver, served by the local daemon on every machine of a tailnet. */
const MAGIC_DNS = '100.100.100.100';
const MAGIC_DNS_TIMEOUT_MS = 1500;

export interface Tailnet {
  ip: string;
  /** The MagicDNS name, when the tailnet has one for this machine. */
  name: string | null;
}

/** 100.64.0.0/10, the range Tailscale hands its addresses from. */
export function isTailnetAddress(address: string): boolean {
  // A name may begin as such an address does: `100.64.boite.example`.
  return /^100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.\d{1,3}\.\d{1,3}$/.test(address);
}

/** fd7a:115c:a1e0::/48, the range Tailscale hands its IPv6 addresses from. */
export function isTailnetV6(address: string): boolean {
  return /^fd7a:115c:a1e0:/i.test(address);
}

/**
 * Whether an interface is Tailscale's own. The address range alone is not
 * proof: 100.64.0.0/10 is also what a carrier or another VPN hands out, and a
 * listener opened there would face a network the owner never chose. Linux and
 * Windows name the interface (`tailscale0`, `Tailscale`); macOS gives it a
 * `utun` number and Android's VpnService a `tun` one, like any other tunnel, so
 * there the Tailscale IPv6 address beside it is what tells.
 */
function isTailscaleInterface(name: string, entries: readonly NetworkInterfaceInfo[]): boolean {
  if (/^tailscale/i.test(name)) return true;
  return /^u?tun\d+$/.test(name) && entries.some((entry) => isTailnetV6(entry.address));
}

/** This machine's tailnet address, or null. `BOITE_TAILNET=0` answers null: tests never open a tailnet port. */
export function tailnetAddress(
  interfaces: NodeJS.Dict<NetworkInterfaceInfo[]> = networkInterfaces(),
  env: Record<string, string | undefined> = process.env,
): string | null {
  if (env['BOITE_TAILNET'] === '0') return null;
  for (const [name, entries] of Object.entries(interfaces)) {
    if (entries === undefined || !isTailscaleInterface(name, entries)) continue;
    const found = entries.find((entry) => (entry.family === 'IPv4' || (entry.family as unknown) === 4) && !entry.internal && isTailnetAddress(entry.address));
    if (found !== undefined) return found.address;
  }
  return null;
}

/** The name MagicDNS gives that address, or null when the tailnet has none or the resolver is silent. */
export async function magicName(ip: string, server = { host: MAGIC_DNS, port: 53 }): Promise<string | null> {
  // Loaded here: only tailnet address lookups need a socket, and the module costs every start.
  const { reverseLookup } = await import('./magic-dns.ts');
  const name = (await reverseLookup(ip, server, MAGIC_DNS_TIMEOUT_MS))?.replace(/\.$/, '').toLowerCase();
  // A hostname of two labels at least: this goes into an address other machines dial.
  return name !== undefined && /^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+$/.test(name) ? name : null;
}

export interface Listening {
  /** The address the server bound: one host, `0.0.0.0` or `::`. */
  host: string;
  port: number;
  /** The server also answers on the tailnet address, through a listener of its own. */
  tailnet: boolean;
  /** Private LAN addresses the server also answers on, each through a listener of its own. */
  lan?: readonly string[];
  publicUrl?: string | null;
}

function origin(host: string, port: number): string {
  return `http://${host.includes(':') ? `[${host}]` : host}:${port}`;
}

const LOOPBACK = new Set(['127.0.0.1', '::1', 'localhost']);

/** The public address as an origin. The setting stores one already; anything else is not an address to give. */
function publicOrigin(publicUrl: string | null | undefined): string | null {
  if (!publicUrl) return null;
  try {
    const url = new URL(publicUrl);
    return url.protocol === 'https:' || url.protocol === 'http:' ? url.origin : null;
  } catch {
    return null;
  }
}

/**
 * The origins another machine dials, best first: the public HTTPS address a
 * phone needs, the tailnet name, the tailnet address, the LAN addresses. The
 * tailnet goes before the LAN, which answers only on the same network. A core
 * that listens on itself only has just its loopback address to give, which
 * reaches it from the same computer and nowhere else.
 */
export function advertisedAddresses(
  listening: Listening,
  tailnet: Tailnet | null,
  lan: string | null = lanAddress(),
): string[] {
  const { host, port } = listening;
  const everywhere = host === '0.0.0.0' || host === '::';
  const addresses: string[] = [];
  const published = publicOrigin(listening.publicUrl);
  if (published !== null) addresses.push(published);
  if (tailnet !== null && (everywhere || listening.tailnet || host === tailnet.ip)) {
    if (tailnet.name !== null) addresses.push(origin(tailnet.name, port));
    addresses.push(origin(tailnet.ip, port));
  }
  for (const address of listening.lan ?? []) addresses.push(origin(address, port));
  if (everywhere && lan !== null) addresses.push(origin(lan, port));
  if (!everywhere && !LOOPBACK.has(host)) addresses.push(origin(host, port));
  if (addresses.length === 0) addresses.push(origin(everywhere ? '127.0.0.1' : host, port));
  return [...new Set(addresses)].slice(0, ADDRESSES_MAX);
}

/**
 * The addresses of a machine a client may send a ticket or a key to: the HTTPS
 * ones when it has any, else the ones written as numbers. It is the client's
 * own rule (`usableAddresses` in the UI), held by the core too: a ticket is
 * made for one of them, and a key lives while the machine still gives the one
 * it was issued for.
 */
export function ticketAddresses(addresses: readonly string[]): string[] {
  const https = addresses.filter((address) => address.startsWith('https://'));
  return https.length > 0 ? https : addresses.filter((address) => /^http:\/\/(\d{1,3}(\.\d{1,3}){3}|\[[0-9a-f:]+\])(:\d+)?$/i.test(address));
}

/**
 * The tailnet address of this machine now, and its name. The name is asked
 * for again when the address changed or `stale` says the last answer is old;
 * a resolver that stays silent once keeps the name it gave for that address.
 */
export async function probeTailnet(known: Tailnet | null, stale: boolean): Promise<Tailnet | null> {
  const ip = tailnetAddress();
  if (ip === null) return null;
  if (known?.ip === ip && !stale) return known;
  const name = await magicName(ip);
  return { ip, name: name ?? (known?.ip === ip ? known.name : null) };
}

/** The addresses a group wants the server to answer on beside its main one. */
export interface ExtraAddresses {
  /** The tailnet address, for the members and for a contact dialing in. */
  tailnet: string | null;
  /** Private LAN addresses, for a phone or a computer on the same network: a member's only. */
  lan: readonly string[];
  /** Private LAN addresses a local network contact dials: a listener there answers the contact routes alone, unless `lan` has it too. */
  contacts?: readonly string[];
}

/** Which of them a client that dials them reaches, through a listener of their own or the main one. */
export interface ExtraReach {
  tailnet: boolean;
  /** The LAN addresses with a listener of their own. */
  lan: string[];
  /** The `contacts` addresses a contact reaches, through a listener of their own, a member's or the main one. */
  contacts?: string[];
}

/** What the server alone can do for the group: answer on more addresses (`server/extra-listeners.ts`). */
export interface NetworkSink {
  /** Keeps a listener on each wanted address and closes the others. */
  also(wanted: ExtraAddresses): ExtraReach;
  /** Whether LAN listeners may open at all: no `--host` or `--lan`, not bound everywhere, policy `network.lan` and `network.groups` on. */
  lanAllowed(): boolean;
  /** Whether a local network contact may reach this core: no `--host`, policy `network.lan` and `network.contacts` on. Bound everywhere counts. */
  contactsLanAllowed?(): boolean;
}
