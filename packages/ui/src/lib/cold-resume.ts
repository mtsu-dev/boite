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
 * account belongs to the switch warnings. An agent with no timer that reported
 * cache use counts an hour from its last reading, as those warnings do; one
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
 * Whether `thread` can compact now: a native session, an ACP agent's `compact`
 * command, and the core's own answer. An older core or a failed read sends as is.
 */
async function canCompact(store: Store, thread: Thread): Promise<boolean> {
  if (!thread.sessionId) return false;
  if (store.providers.find(provider => provider.id === thread.providerId)?.protocol === 'acp'
    && !thread.commands.some(command => command.name === 'compact')) return false;
  try { return (await store.threadCapabilities(thread.id))?.compaction.available ?? false; }
  catch { return false; }
}

/**
 * What a send to `thread` does about an expired cache: `send` when nothing is
 * cold, the thread cannot compact or this device keeps `send`; `compact` when
 * it keeps that; otherwise the question, whose answer it keeps when asked to.
 */
export async function coldResume(store: Store, thread: Thread, now = Date.now()): Promise<ColdResumeAnswer> {
  const kept = chatPrefs.coldResume;
  if (kept === 'send') return 'send';
  const tokens = coldPrefix(thread, now);
  if (tokens === null || !await canCompact(store, thread)) return 'send';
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

/** A second Enter while the question is open waits for its answer. */
let asking = false;

/**
 * What the composer does with a prompt for `thread` sent with `choice`:
 * `send` it now, `stop` (cancelled, already asking, or the compaction was
 * refused: the text stays in the box), or `compact`, the compaction started
 * and the prompt joins the queue, which sends it once that turn ends. A send
 * that changes the agent, account or model meets the switch warnings instead.
 */
export async function coldSend(store: Store, thread: Thread, choice: Choice): Promise<'send' | 'stop' | 'compact'> {
  if (!keepsModel(store, thread, choice)) return 'send';
  if (asking) return 'stop';
  asking = true;
  let answer: ColdResumeAnswer;
  try { answer = await coldResume(store, thread); } finally { asking = false; }
  if (answer !== 'compact') return answer === 'send' ? 'send' : 'stop';
  return store.openThread?.id === thread.id && await store.compact() ? 'compact' : 'stop';
}
