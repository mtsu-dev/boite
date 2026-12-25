import { RpcErrorCode, type Contact } from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeContext } from './context';
import { policyRefusal } from './policy';
import { parseUrl } from '../parse-url';

export function assertLocalContact(ctx: FakeContext): void {
  if (ctx.policy.values.network?.lan === false) throw policyRefusal(ctx, 'network.lan');
}

/** URL has already normalized IPv4 and compressed bracketed IPv6 literals. */
function allowsPlainHttp(host: string): boolean {
  if (host.startsWith('[')) return host === '[::1]' || host.startsWith('[fd7a:115c:a1e0:');
  if (!/^[\d.]+$/.test(host) || host === '127.0.0.1') return true;
  const [first, second] = host.split('.').map(Number);
  return first === 100 && second !== undefined && second >= 64 && second <= 127;
}

/** Mirrors repairedOrigin without making DNS queries or inspecting the machine's adapters. */
export function repairContactOrigin(ctx: FakeContext, contact: Contact, raw: string): void {
  const data = { field: 'url' };
  if (contact.role !== 'guest') throw new RpcFailure({ code: RpcErrorCode.Refused, data, message: 'url: this contact dials this core, which keeps no address for it' });
  const url = parseUrl(raw);
  if (!url || !/^https?:$/.test(url.protocol) || url.pathname !== '/' || url.search || url.hash || url.username || url.password) {
    throw new RpcFailure({ code: RpcErrorCode.InvalidParams, data, message: 'url: expected an http or https origin' });
  }
  if (url.protocol === 'http:' && /^(?:10|192\.168|172\.(?:1[6-9]|2\d|3[01]))\.\d+(?:\.\d+){1,2}$/.test(url.hostname)) {
    if (!contact.lan || !url.port) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, data, message: 'url: expected a private address with a port for a local contact' });
    assertLocalContact(ctx);
  } else {
    if (url.protocol === 'http:' && !allowsPlainHttp(url.hostname)) {
      throw new RpcFailure({ code: RpcErrorCode.InvalidParams, data, message: 'url: expected https, or http to a tailnet name or address, or numeric loopback' });
    }
    delete contact.lan;
  }
  contact.url = url.origin;
}
