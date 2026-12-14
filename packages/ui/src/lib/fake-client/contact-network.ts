import { RpcErrorCode, type Contact } from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeContext } from './context';
import { policyRefusal } from './policy';

export function assertLocalContact(ctx: FakeContext): void {
  if (ctx.policy.values.network?.lan === false) throw policyRefusal(ctx, 'network.lan');
}

/** Mirrors repairedOrigin without making DNS queries or inspecting the machine's adapters. */
export function repairContactOrigin(ctx: FakeContext, contact: Contact, raw: string): void {
  const data = { field: 'url' };
  if (contact.role !== 'guest') throw new RpcFailure({ code: RpcErrorCode.Refused, data, message: 'url: this contact dials this core, which keeps no address for it' });
  const url = URL.canParse(raw) ? new URL(raw) : null;
  if (!url || !/^https?:$/.test(url.protocol) || url.pathname !== '/' || url.search || url.hash || url.username || url.password) {
    throw new RpcFailure({ code: RpcErrorCode.InvalidParams, data, message: 'url: expected an http or https origin' });
  }
  if (url.protocol === 'http:' && /^(?:10|192\.168|172\.(?:1[6-9]|2\d|3[01]))\.\d+(?:\.\d+){1,2}$/.test(url.hostname)) {
    if (!contact.lan || !url.port) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, data, message: 'url: expected a private address with a port for a local contact' });
    assertLocalContact(ctx);
  } else delete contact.lan;
  contact.url = url.origin;
}
