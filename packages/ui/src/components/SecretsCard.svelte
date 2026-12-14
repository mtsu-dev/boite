<script lang="ts">
  import type { SecretHeld } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { dayClock } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import { go } from '../lib/view-history.svelte';
  import InfoTip from './InfoTip.svelte';

  /**
   * Settings > Accounts: the keys conversations hold right now, the one place
   * that lists them all. Names, lifetimes and use counts only, never a value;
   * Revoke erases one before its limit, as its card's receipt does.
   */
  let { store }: { store: Store } = $props();
  const s = strings.secrets;
  let busy = $state<string | null>(null);

  function threadTitle(row: SecretHeld): string {
    return store.threads.find(thread => thread.id === row.threadId)?.title || s.unknownThread;
  }

  function limit(row: SecretHeld): string {
    if (row.lifetime === 'once') return s.heldOnce;
    if (row.lifetime === 'turn') return s.heldTurn;
    if (row.lifetime === 'conversation' || row.expiresAt === null) return s.heldConversation;
    return fill(s.heldUntil, { time: dayClock(row.expiresAt) });
  }

  function uses(row: SecretHeld): string {
    return row.uses === 0 ? s.heldNoUse : row.uses === 1 ? s.heldUse : fill(s.heldUses, { count: String(row.uses) });
  }

  /** The project whose menu opened this section (Manage project > Keys for agents), none from Settings. */
  let from = $derived(store.settingsSection?.id === 'secrets' ? store.settingsSection.project : undefined);

  /** Back to the view the menu was picked over, or to the threads when none is left. */
  async function back(): Promise<void> {
    if (!await go(-1)) store.showChat();
  }

  async function revoke(row: SecretHeld): Promise<void> {
    if (busy) return;
    busy = row.ref;
    try { await store.secrets.revokeSecret(row.threadId, row.ref); } finally { busy = null; }
  }
</script>

<section class="card" id="settings-secrets" data-testid="secrets-card">
  <h2 class="ui-label-box"><span class="ui-label">{s.heading}</span><InfoTip topic={s.heading} text={s.info} /></h2>
  {#if from}
    <p class="from" data-testid="secrets-from"><span>{fill(s.sharedByProjects, { project: from })}</span>
      <button type="button" class="ghost" data-testid="secrets-from-back" onclick={back}><span class="ui-label">{s.back}</span></button></p>
  {/if}
  <p class="muted" data-testid="secrets-storage" data-storage="memory">{s.transit}</p>
  {#if store.secrets.heldSecrets.length === 0}
    <p class="muted empty" data-testid="secrets-held-empty">{s.heldEmpty}</p>
  {:else}
    <ul class="held" aria-label={s.heldListLabel} data-testid="secrets-held">
      {#each store.secrets.heldSecrets as row (row.ref)}
        <li data-testid="secrets-held-row">
          <div class="what">
            <span class="name mono">{row.name}</span>
            <span class="thread" title={threadTitle(row)}>{threadTitle(row)}</span>
          </div>
          <span class="detail">{limit(row)} · {uses(row)}</span>
          <button type="button" class="ghost" data-testid="secrets-held-revoke" aria-label={fill(s.revokeLabel, { name: row.name })}
            disabled={busy !== null} onclick={() => revoke(row)}><span class="ui-label">{s.revoke}</span></button>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .empty { margin-top: var(--space-3); }
  .from { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 12px; margin: 0 0 var(--space-2); font-size: var(--text-sm); }
  .from button { height: var(--control-sm); font-size: var(--text-sm); }
  .held { display: flex; flex-direction: column; list-style: none; margin: var(--space-3) 0 0; padding: 0; }
  /* A line between every two rows, as between a card's settings (styles/settings.css). */
  .held li { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; align-items: center; gap: 4px 12px; padding: var(--space-3) 0; }
  .held li + li { border-top: 1px solid var(--color-border); }
  .what { display: flex; align-items: baseline; gap: 10px; min-width: 0; }
  .name { flex: none; font-size: var(--text-sm); }
  .thread, .detail { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .thread { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .detail { white-space: nowrap; }
  .held button { height: var(--control-sm); color: var(--color-muted-foreground); font-size: var(--text-sm); }
  /* A phone keeps the name and the button on one line and puts the limit under them. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .held li { grid-template-columns: minmax(0, 1fr) auto; }
    .detail { grid-row: 2; grid-column: 1; }
    .held button { grid-row: 1; grid-column: 2; }
  }
</style>
