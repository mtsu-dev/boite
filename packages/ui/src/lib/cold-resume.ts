/*
 * A message sent to a long conversation whose prompt cache expired. The
 * provider then reads the whole conversation again uncached; compacting first
 * replaces it with a summary. Measured on one owner's journal from 2026-11-17
 * to 2026-12-04, with automatic compaction at its default: 7% of Claude's
 * user messages, 21% of Codex's and 14% of OpenCode's met an uncached prefix
 * of 60k tokens or more after such a pause, and compacting first would have
 * saved more than it cost (`docs/internals/context.md`, "Resuming after a
 * long pause"). The composer asks, or applies the answer this device kept
 * (`chatPrefs.coldResume`).
 */

import { contextTokens, type Thread, type ThreadSummary } from '@boite/contracts';
import { chatPrefs, setChatPref } from './chat-prefs.svelte';
import { confirm } from './confirm.svelte';
import { formatTokens } from './format';
import { promptCacheState } from './prompt-cache';
import { fill, strings } from './strings';
import { CACHE_LIFETIME_MS } from './switch-warning';
import { keepsModel } from './composer-choice';
import type { Choice, Store } from './store.svelte';

/**
 * From here a compaction pays for itself: it leaves about 21k tokens (the
 * 2026-11-15 trial behind the core's `COLD_WAKE`, which uses the same size),
 * so a smaller conversation has little left to cut.
 */
export const COLD_RESUME_TOKENS = 60_000;

type Cold = Pick<ThreadSummary, 'context' | 'promptCache' | 'model' | 'accountId'>;

/**
 * The tokens a send would make the provider read uncached, when there are
 * enough of them to ask, or null. A timed cache (`promptCache`) is cold past
 * its lifetime and any best-effort extension; one left by another model or
 * account is not counted (`switched`). An agent with no timer that reported
 * cache use counts an hour from its last reading, as the switch warnings do; one
 * that reports none reads every request whole, so a pause changes nothing.
 */
export function coldPrefix(thread: Cold, now = Date.now()): number | null {
  const tokens = contextTokens(thread.context);
  if (tokens === null || tokens < COLD_RESUME_TOKENS) return null;
  const cache = thread.promptCache;
  if (cache) {
    const state = promptCacheState(cache, thread, now);
    return state.kind === 'cold' && !state.switched ? tokens : null;
  }
  return (thread.context?.breakdown?.cache ?? 0) > 0 && now - thread.context!.at >= CACHE_LIFETIME_MS ? tokens : null;
}

/** What the send does: go as is, compact first and go after, or stay in the box. */
export type ColdResumeAnswer = 'send' | 'compact' | 'cancel';

/**
 * Whether `thread` can compact now, as the core answers it (`threads.capabilities`,
 * which knows each agent's way to compact); without a session there is nothing
 * to ask it. A failed read sends as is.
 */
async function canCompact(store: Store, thread: Thread): Promise<boolean> {
  if (!thread.sessionId) return false;
  try { return (await store.threadCapabilities(thread.id))?.compaction.available ?? false; }
  catch { return false; }
}

/**
 * What a send to `thread` does about an expired cache: `send` when nothing is
 * cold, the thread cannot compact or this device keeps `send`; `compact` when
 * it keeps that; otherwise the question, whose answer it keeps when asked to.
 * `still` says whether the send still stands once the core answered: if not,
 * nothing is asked and the answer is `cancel`.
 */
export async function coldResume(store: Store, thread: Thread, still: () => boolean = () => true, now = Date.now()): Promise<ColdResumeAnswer> {
  const kept = chatPrefs.coldResume;
  if (kept === 'send') return 'send';
  const tokens = coldPrefix(thread, now);
  if (tokens === null || !await canCompact(store, thread)) return 'send';
  if (!still()) return 'cancel';
  if (kept === 'compact') return 'compact';
  const { choice, remember } = await confirm.decide({
    title: fill(strings.composer.coldTitle, { tokens: formatTokens(tokens) }),
    body: strings.composer.coldBody,
    confirmLabel: strings.composer.coldCompact,
    altLabel: strings.composer.coldSend,
    cancelLabel: strings.common.cancel,
    remember: strings.composer.coldRemember
  });
  if (choice === 'cancel') return 'cancel';
  const answer = choice === 'confirm' ? 'compact' : 'send';
  if (remember) setChatPref('coldResume', answer);
  return answer;
}

/**
 * Whether a send to `thread` with `choice` may meet the question, answered
 * without waiting so a warm send empties the box at once: something is cold,
 * this device does not keep `send`, and the send keeps the agent, account and
 * model (a compaction would run on the old selection).
 */
export function coldAsks(store: Store, thread: Thread, choice: Choice, now = Date.now()): boolean {
  return chatPrefs.coldResume !== 'send' && coldPrefix(thread, now) !== null && keepsModel(store, thread, choice);
}

/** A second Enter while the question is open waits for its answer. */
let asking = false;

/**
 * What the composer does with a prompt for `thread` that `coldAsks` let
 * through: `send` it now, `stop` (cancelled, already asking, the compaction
 * refused, or the owner left the thread or changed the box meanwhile: the text
 * stays where it is), or `compact`, the compaction started and the prompt joins
 * the queue, which sends it once that turn ends. `unchanged` says whether the
 * box still holds the prompt: what was typed during the wait is never taken.
 */
export async function coldSend(store: Store, thread: Thread, unchanged: () => boolean): Promise<'send' | 'stop' | 'compact'> {
  if (asking) return 'stop';
  asking = true;
  const still = () => store.openThread?.id === thread.id && unchanged();
  let answer: ColdResumeAnswer;
  try { answer = await coldResume(store, thread, still); } finally { asking = false; }
  if (answer === 'cancel' || !still()) return 'stop';
  if (answer === 'send') return 'send';
  return await store.compact() && store.openThread?.id === thread.id ? 'compact' : 'stop';
}
