import type { Store } from './store.svelte';

/**
 * A model id the agent reported by itself (a refusal fallback's), named for
 * reading: as this account's catalogue names it, else Claude's own spelling
 * of its ids (`claude-opus-4-8` is Opus 4.8), else the id.
 */
export function modelLabel(store: Store, providerId: string, accountId: string, id: string): string {
  const listed = store.modelOf({ providerId, accountId, model: id, effort: null, permissionMode: 'default', speed: null });
  if (listed && listed.name !== listed.id) return listed.name;
  const claude = /^claude-([a-z]+)-(\d+)(?:-(\d{1,2}))?(?:-\d{8})?$/.exec(id);
  if (!claude) return id;
  const [, family, major, minor] = claude;
  return `${family![0]!.toUpperCase()}${family!.slice(1)} ${major}${minor ? `.${minor}` : ''}`;
}
