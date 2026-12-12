import { ContextRequestError, resolveContextFor, resolveContextOn, RpcErrorCode, type Thread, type ThreadContextMode } from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeContext } from './context';

type Provider = FakeContext['providers'][number];

/** The core's `checkContext`: the same resolution and the same refusal, by field. */
export function fakeContextMode(provider: { protocol: string; name: string; id?: string; quirks?: readonly string[] }, request: unknown): ThreadContextMode | null {
  return byField(() => resolveContextFor(provider, request));
}

/** The core's `checkContextOn`: the thread's mode on `provider`, which it moves to, its own when it stays. */
export function fakeContextModeOn(ctx: FakeContext, thread: Thread, provider: Provider): ThreadContextMode | null | undefined {
  if (provider.id === thread.providerId) return thread.contextMode;
  return byField(() => resolveContextOn(provider, thread.contextMode, ctx.providers.find((entry) => entry.id === thread.providerId)?.name ?? thread.providerId));
}

function byField<T>(resolve: () => T): T {
  try {
    return resolve();
  } catch (error) {
    if (error instanceof ContextRequestError) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: error.message, data: { field: `context.${error.field}` } });
    throw error;
  }
}
