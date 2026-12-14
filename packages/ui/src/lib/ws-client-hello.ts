// Picks the credential a `hello` carries: a device admission or signature, then a ticket, a grant or the token.
import type { RpcParams } from '@boite/contracts';
import type { DeviceKey } from './device-key';

export interface HelloCredentials {
  key: DeviceKey | null;
  coreId: string | null;
  grant: string | null;
  nonce: string;
  ticket: string | null;
  token: string;
  /** The name a grant admits this device under. */
  name: string;
}

export function helloCredential(c: HelloCredentials): Partial<RpcParams<'hello'>> {
  if (c.key !== null && c.grant !== null) return { grant: c.grant, nonce: c.nonce, device: c.key.admit(c.grant, c.name) };
  if (c.key !== null && c.coreId !== null) return { device: c.key.hello(c.coreId) };
  if (c.ticket !== null) return { ticket: c.ticket };
  return c.grant === null ? { token: c.token } : { grant: c.grant, nonce: c.nonce };
}
