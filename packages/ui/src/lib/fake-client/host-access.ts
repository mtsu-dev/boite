import { RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeContext, FakeMethods } from './context';

/**
 * Host access in the fake core: no agents socket here, so no mochi asks and
 * there is no card to answer. The core's own answers are in `host/access.ts`.
 */
export function hostAccessMethods(_ctx: FakeContext) {
  return {
    'host.request': async () => {
      throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'host access: this machine has no agents socket; only BoiteOS grants access to the machine', data: {} });
    },
    'host.status': async () => ({ access: null }),
    'host.list': async () => ({ access: [] }),
    'host.answer': async params => {
      throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `host access: no pending request ${params.requestId} on this conversation`, data: {} });
    },
    'host.close': async () => ({ closed: false, access: null }),
  } satisfies Partial<FakeMethods>;
}
