/*
 * The owner's own reverse proxies (`trustedProxies`, or the comma list in
 * `BOITE_TRUSTED_PROXIES`, which replaces it). Behind one, every outside
 * client of a public route shares the proxy's address, so one sender's bad
 * tokens would turn the others away with it. Only the trigger webhook and the
 * remote MCP routes read the sender from `X-Forwarded-For` through this list;
 * RPC, pairing and the other peer routes never do.
 */
import { BlockList, isIP } from 'node:net';
import { trustedProxyEntry } from '@boite/contracts';
import { isLoopbackAddress } from './peer.ts';

/** A bare address from a forwarded entry: brackets, a port and an IPv4-in-IPv6 prefix taken off; null when it is none. */
export function forwardedAddress(entry: string): string | null {
  let address = entry.trim().toLowerCase();
  const bracketed = /^\[([^\]]+)\](?::\d+)?$/.exec(address);
  if (bracketed) address = bracketed[1]!;
  else if (/^\d+\.\d+\.\d+\.\d+:\d+$/.test(address)) address = address.slice(0, address.lastIndexOf(':'));
  const mapped = /^::ffff:(\d+\.\d+\.\d+\.\d+)$/.exec(address);
  if (mapped) address = mapped[1]!;
  return isIP(address) === 0 ? null : address;
}

export class TrustedProxies {
  #key: string | null = null;
  #list: BlockList | null = null;
  #warned = '';

  constructor(private readonly read: () => { setting: string[] | undefined; env: string | undefined }, private readonly warn: (message: string) => void = () => undefined) {}

  /** The list in force, rebuilt when the setting or the variable changes; null when empty. */
  list(): BlockList | null {
    const { setting, env } = this.read();
    const fromEnv = env !== undefined && env.trim() !== '';
    const raw = fromEnv ? env.split(',').map(item => item.trim()).filter(Boolean) : setting ?? [];
    const key = raw.join(',');
    if (key === this.#key) return this.#list;
    const entries: string[] = [];
    const bad: string[] = [];
    for (const item of raw) {
      const entry = trustedProxyEntry(item);
      if (entry === null) bad.push(item);
      else entries.push(entry);
    }
    if (bad.length > 0 && this.#warned !== key) {
      this.#warned = key;
      this.warn(`${fromEnv ? 'BOITE_TRUSTED_PROXIES' : 'trustedProxies'}: ${bad.map(item => JSON.stringify(item)).join(', ')} ignored; expected IP addresses or CIDR ranges, such as 127.0.0.1 or 10.0.0.0/8`);
    }
    const list = new BlockList();
    for (const entry of entries) {
      const [address, bits] = entry.split('/') as [string, string | undefined];
      const family = isIP(address) === 6 ? 'ipv6' : 'ipv4';
      if (bits === undefined) list.addAddress(address, family);
      else list.addSubnet(address, Number(bits), family);
    }
    this.#key = key;
    this.#list = entries.length > 0 ? list : null;
    return this.#list;
  }
}

/** Whether an address is one of the trusted proxies. */
export function trusted(list: BlockList, address: string): boolean {
  const plain = forwardedAddress(address);
  if (plain === null) return false;
  return list.check(plain, isIP(plain) === 6 ? 'ipv6' : 'ipv4');
}

/**
 * The sender behind a trusted proxy: the right-most `X-Forwarded-For` entry
 * that is not itself a trusted proxy, or null when the peer is no trusted
 * proxy or names nobody else.
 */
export function forwardedSender(list: BlockList | null, peer: string | null, headers: Pick<Headers, 'get'>): string | null {
  if (list === null || peer === null || !trusted(list, peer)) return null;
  const hops = (headers.get('x-forwarded-for') ?? '').split(',');
  for (let at = hops.length - 1; at >= 0; at--) {
    const hop = forwardedAddress(hops[at]!);
    if (hop === null) return null;
    if (!trusted(list, hop)) return hop;
  }
  return null;
}

/**
 * Who a stranger's request to a peer route is counted under, or null for one
 * never counted. Tailscale Funnel hands what it receives from the internet
 * over from loopback, marked `Tailscale-Funnel-Request` and with the sender in
 * `X-Forwarded-For`, both set by tailscaled whatever the sender wrote
 * (`contacts/funnel.ts`): those count under the sender. Other loopback
 * requests are this machine's own.
 *
 * `trusted`: the owner's reverse proxies (above), passed
 * by the trigger webhook and remote MCP routes only. A request from one counts
 * under the right-most `X-Forwarded-For` entry that is not itself a trusted proxy.
 */
export function strangerAddress(address: string | null, headers: Pick<Headers, 'get'>, trusted: BlockList | null = null): string | null {
  const forwarded = forwardedSender(trusted, address, headers);
  if (forwarded !== null) return forwarded;
  if (address === null || !isLoopbackAddress(address)) return address;
  if (headers.get('tailscale-funnel-request') !== '?1') return null;
  return headers.get('x-forwarded-for')?.split(',').pop()?.trim() || 'funnel';
}
