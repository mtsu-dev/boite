/*
 * The Whip's tally on the cores (packages/core/src/whips.ts): each crack is
 * kept by the machine whose conversation is open, and today's cracks are read
 * back for the rich presence. Usage draws the rest (`WhipStats.svelte`).
 */
import { RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from '../rpc-error';
import type { Store } from '../store.svelte';
import { dayEdges } from '../usage';

class WhipTally {
  /** Cracks this app recorded since it opened: the presence reads the day again when it moves. */
  cracks = $state(0);
}

export const whipTally = new WhipTally();

/** A core older than the tally has no such method: the crack is simply not counted there. */
function unsupported(error: unknown): boolean {
  return error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound;
}

/**
 * Keeps one crack on `store`, over the conversation it has open, or over none.
 * A conversation the core no longer knows (a draft, one just removed) counts
 * as none. A machine not connected counts nothing.
 */
export async function recordCrack(store: Store): Promise<void> {
  const client = store.client;
  if (!client || store.connection !== 'ready') return;
  const threadId = store.openThread?.id ?? null;
  try {
    await client.call('whips.record', { threadId });
  } catch (error) {
    if (unsupported(error)) return;
    if (threadId === null || !(error instanceof RpcFailure && error.code === RpcErrorCode.NotFound)) throw error;
    await client.call('whips.record', { threadId: null });
  }
  whipTally.cracks += 1;
}

/** The cracks one machine kept since local midnight; null when it could not say. */
export async function whipsToday(store: Store, now = Date.now()): Promise<number | null> {
  const client = store.client;
  if (!client || store.connection !== 'ready') return null;
  try {
    return (await client.call('whips.stats', { edges: dayEdges(1, now) })).total;
  } catch {
    return null;
  }
}

/** Today's cracks over every machine that answered, null when none did. One `now` for all, as the tokens. */
export async function whipsAcross(stores: readonly Store[], now = Date.now()): Promise<number | null> {
  const totals = (await Promise.all(stores.map(store => whipsToday(store, now)))).filter((total): total is number => total !== null);
  return totals.length > 0 ? totals.reduce((sum, total) => sum + total, 0) : null;
}
