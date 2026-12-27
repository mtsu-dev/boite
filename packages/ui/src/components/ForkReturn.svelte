<script module lang="ts">
  /** The last send, per conversation: sent again under the same id, after a lost answer or from a form that came back, it makes one letter. */
  const attempts = new Map<string, { text: string; id: string }>();
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import { clearStash, readStash, writeStash } from '../lib/prefs';
  import type { ThreadSummary } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';
  let { store, thread }: { store: Store; thread: ThreadSummary } = $props();
  /** What is written stays on the device, beside the composer's stashes, until it is sent. */
  const key = untrack(() => `fork:${store.threadKey(thread.id)}`);
  let summary = $state(readStash(key) ?? '');
  $effect(() => { if (summary) writeStash(key, summary); else clearStash(key); });
  let pending = $state(false);
  let sent = $state(false);
  let open = $state(untrack(() => summary !== ''));
  const source = $derived(thread.forkOrigin ? store.rowOf(thread.forkOrigin.threadId) : undefined);
  const unavailable = $derived(store.connection !== 'ready' || thread.archived || !source || source.archived);
  async function submit() {
    if (pending || unavailable || !summary.trim() || summary.length > 4000) return;
    const last = attempts.get(key);
    const attempt = last?.text === summary ? last : { text: summary, id: crypto.randomUUID() };
    attempts.set(key, attempt);
    pending = true;
    try {
      const receipt = await store.mergeBack(thread.id, attempt.text, attempt.id);
      if (!receipt) return;
      sent = true; open = false; summary = '';
      // Left before the answer, and written on since: the text on the device is the newer form's.
      if (readStash(key) === attempt.text) clearStash(key);
    } finally { pending = false; }
  }
</script>

{#if thread.forkOrigin}
  <section class="fork" data-testid="fork-return" aria-label={strings.chat.forkOrigin}>
    <div class="origin"><span class="ui-label">{strings.chat.forkOrigin}</span><button type="button" class="ghost" data-preload-thread={source && !source.archived ? source.id : undefined} disabled={!source || source.archived} onclick={() => void store.open(thread.forkOrigin!.threadId)}><span class="ui-label">{source?.title ?? strings.chat.forkSourceUnavailable}</span></button></div>
    <small>{thread.forkOrigin.mode === 'native' ? strings.chat.forkNative : strings.chat.forkSeeded}</small>
    <details bind:open>
      <summary>{strings.chat.forkReturn}</summary>
      <form onsubmit={event => { event.preventDefault(); void submit(); }}>
        <label for="fork-summary">{strings.chat.forkSummary}</label>
        <textarea id="fork-summary" bind:value={summary} disabled={pending || unavailable} maxlength="4000" rows="3" data-testid="fork-return-text"></textarea>
        <div class="actions"><small class="ui-label">{summary.length}/4000</small><button type="submit" disabled={pending || unavailable || !summary.trim()} data-testid="fork-return-send"><span class="ui-label">{pending ? strings.app.loading : strings.chat.forkReturn}</span></button></div>
      </form>
    </details>
    {#if sent}<p role="status">{strings.chat.forkReturned}</p>{/if}
  </section>
{/if}

<style>
  .fork { flex: none; max-height: 40%; overflow-x: hidden; overflow-y: auto; border-bottom: 1px solid var(--color-border); padding: 8px 20px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .origin { display: flex; align-items: center; flex-wrap: wrap; gap: 4px 8px; }
  .origin button { min-width: 0; max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: inherit; }
  summary { cursor: pointer; min-height: 32px; padding: 8px 0; }
  form { max-width: var(--content); margin-top: 4px; }
  label { display: block; margin-bottom: 6px; }
  textarea { width: 100%; resize: vertical; min-height: 80px; font: inherit; }
  .actions { display: flex; align-items: center; justify-content: space-between; gap: 12px; margin: 6px 0; }
  p { margin: 4px 0; color: var(--color-success); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .fork { padding: 4px 10px; } summary, button { min-height: var(--touch-target); } }
</style>
