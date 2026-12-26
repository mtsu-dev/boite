import { whenIdle } from './idle';
import { LazyComponent } from './lazy-component.svelte';
import { parts } from './nested-parts';

/**
 * Chunks outside `deferred-parts.ts` because they draw its parts through
 * `Deferred` themselves: the question at the top of the composer, the
 * permission row a run draws for its call, and the context meter's details,
 * which a hover opens, never the first screen. The composer fetches them at
 * idle, on a link that can spare the bytes (the rule of `prefetch.ts`, which
 * this file cannot import without a cycle through the pages it warms), so the
 * first ask draws at once. The question comes with its card: a head that drew
 * "Loading" for it moved the conversation twice.
 */
export const threadDecision = new LazyComponent(() => Promise.all([import('../components/ThreadDecision.svelte'), parts.QuestionCard.load()]).then(([head]) => head));
export const permissionCard = new LazyComponent(() => import('../components/PermissionCard.svelte'));
export const contextPopup = new LazyComponent(() => import('../components/ContextPopup.svelte'));

/** The idle fetch of these chunks; returns its cancel for an effect. */
export function prefetchIdleParts(): () => void {
  const link = (globalThis.navigator as (Navigator & { connection?: { saveData?: boolean; effectiveType?: string } }) | undefined)?.connection;
  if (link?.saveData || ['slow-2g', '2g', '3g'].includes(link?.effectiveType ?? '')) return () => undefined;
  return whenIdle(() => { for (const part of [threadDecision, permissionCard, contextPopup]) void part.load().catch(() => undefined); });
}
