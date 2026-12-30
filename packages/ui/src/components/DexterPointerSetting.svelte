<script lang="ts">
  import { untrack } from 'svelte';
  import { KeyRound, Server } from '@lucide/svelte';
  import { dexterServerUrl } from '@boite/contracts';
  import { errorText } from '../lib/errors';
  import { strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import InfoTip from './InfoTip.svelte';
  import LinkNote from './LinkNote.svelte';

  /**
   * The server address and key under the Dexter pointer experiment switch
   * (docs/experiments.md#dexter-pointer). The key goes to the core once and is
   * never read back: the page only learns whether one is saved.
   */
  let { store }: { store: Store } = $props();
  const uid = $props.id();

  let saved = $derived(store.settings?.dexterPointerUrl ?? '');
  let url = $state('');
  let dirty = $state(false);
  $effect(() => {
    const next = saved;
    untrack(() => { if (!dirty) url = next; });
  });
  let validUrl = $derived(url.trim() === '' || dexterServerUrl(url.trim()) !== null);

  let key = $state('');
  let keyError = $state('');
  let keySaved = $state<boolean | null>(null);
  let saving = $state(false);
  $effect(() => {
    const client = store.client;
    if (!client) return;
    let live = true;
    void client.call('desktop.pointerKey', {}).then((answer) => { if (live) keySaved = answer.keySaved; }, () => undefined);
    return () => { live = false; };
  });

  async function saveUrl() {
    if (!validUrl) return;
    const next = url.trim() === '' ? null : dexterServerUrl(url.trim());
    if ((next ?? '') === saved) { dirty = false; return; }
    saving = true;
    const ok = await store.saveSettings({ dexterPointerUrl: next }).finally(() => { saving = false; });
    if (ok) dirty = false;
  }

  async function saveKey(value: string | null) {
    const client = store.client;
    if (!client) return;
    saving = true;
    try {
      keySaved = (await client.call('desktop.pointerKey', { key: value })).keySaved;
      key = '';
      keyError = '';
    } catch (error) {
      keyError = errorText(error);
    } finally { saving = false; }
  }
</script>

{#if store.owner && store.settings?.dexterPointer === true}
  <div class="option" data-testid="dexter-pointer-settings">
    <span class="icon"><Server size={18} strokeWidth={1.75} /></span>
    <label for="{uid}-url" class="name"><span class="ui-label">{strings.settings.dexterPointerUrl}</span><InfoTip topic={strings.settings.dexterPointerUrl} text={strings.settings.dexterPointerUrlHint} /></label>
    <input id="{uid}-url" type="url" spellcheck="false" autocomplete="off" placeholder="ws://" data-testid="dexter-pointer-url"
      aria-invalid={!validUrl} disabled={saving} bind:value={url}
      oninput={() => { dirty = true; }} onchange={() => void saveUrl()} />

    <span class="icon"><KeyRound size={18} strokeWidth={1.75} /></span>
    <label for="{uid}-key" class="name"><span class="ui-label">{strings.settings.dexterPointerKey}</span><InfoTip topic={strings.settings.dexterPointerKey} text={strings.settings.dexterPointerKeyHint} /></label>
    <span class="field">
      <input id="{uid}-key" type="password" autocomplete="off" data-testid="dexter-pointer-key" disabled={saving} bind:value={key}
        aria-invalid={!!keyError} aria-describedby={keyError ? `${uid}-key-error` : undefined} oninput={() => { keyError = ''; }}
        placeholder={keySaved ? strings.settings.dexterPointerKeySaved : strings.settings.dexterPointerKeyNone} />
      <button type="button" class="small" data-testid="dexter-pointer-save-key" disabled={saving || key.trim() === '' || store.link === 'plain'} onclick={() => void saveKey(key.trim())}>
        <span class="ui-label">{strings.settings.dexterPointerSaveKey}</span>
      </button>
      {#if keySaved}
        <button type="button" class="quiet small" data-testid="dexter-pointer-remove-key" disabled={saving} onclick={() => void saveKey(null)}>
          <span class="ui-label">{strings.settings.dexterPointerRemoveKey}</span>
        </button>
      {/if}
    </span>
    <div class="link"><LinkNote link={store.link} typed={key !== ''} /></div>
    {#if keyError}<p class="field-error" id="{uid}-key-error" role="alert">{keyError}</p>{/if}
  </div>
{/if}

<style>
  .option { display: grid; grid-template-columns: 34px minmax(0, 1fr) minmax(0, 1.4fr); align-items: center; column-gap: 14px; row-gap: 10px; margin: 4px 0 8px; padding: 14px 16px; border: 1px solid var(--color-border); border-radius: var(--radius-md); background: var(--color-surface-2); }
  .icon { display: grid; place-items: center; width: 34px; height: 34px; border-radius: var(--radius-sm); background: var(--color-surface); border: 1px solid var(--color-border); color: var(--color-muted-foreground); }
  .name { display: flex; align-items: center; gap: 4px 8px; color: var(--color-foreground); font-size: var(--text-base); font-weight: 500; }
  .field { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .field input { flex: 1; min-width: 0; }
  .link { grid-column: 1 / -1; }
  .link:empty { display: none; }
  .field-error { grid-column: 1 / -1; margin: 0; color: var(--color-danger); font-size: var(--text-sm); overflow-wrap: anywhere; }
  input[aria-invalid='true'] { border-color: var(--color-danger); }
  @media (max-width: 480px) {
    .option { grid-template-columns: minmax(0, 1fr); padding: 12px 14px; }
    .icon { display: none; }
    /* The key keeps the full width; its buttons go under it. */
    .field { flex-wrap: wrap; }
    .field input { flex-basis: 100%; }
  }
</style>
