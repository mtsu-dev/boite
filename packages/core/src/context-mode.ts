import { ContextRequestError, resolveContextFor, resolveContextOn } from '@boite/contracts';
import type { ThreadContextMode } from '@boite/contracts';
import { invalidParams } from './errors.ts';

/** Set in the environment of a conversation with a context mode, to its label, so the user's hooks can stay quiet. */
export const CONTEXT_ENV = 'BOITE_CONTEXT';
/** `0` when the mode drops guides: a hook that adds a guide of its own (a brain's) prints nothing. */
export const CONTEXT_GUIDES_ENV = 'BOITE_GUIDES';

/**
 * The mode a `context` request resolves to on this provider, or null for the
 * whole setup. Refuses, with the field, what the request or the provider
 * cannot honour.
 */
export function checkContext(provider: Parameters<typeof resolveContextFor>[0], request: unknown): ThreadContextMode | null {
  return byField(() => resolveContextFor(provider, request));
}

/** `resolveContextOn`, refused by field: a thread's mode on the provider it moves to. */
export function checkContextOn(provider: Parameters<typeof resolveContextFor>[0], mode: ThreadContextMode | null | undefined, from: string): ThreadContextMode | null {
  return byField(() => resolveContextOn(provider, mode, from));
}

function byField<T>(resolve: () => T): T {
  try {
    return resolve();
  } catch (error) {
    if (error instanceof ContextRequestError) throw invalidParams(error.message, { field: `context.${error.field}` });
    throw error;
  }
}
