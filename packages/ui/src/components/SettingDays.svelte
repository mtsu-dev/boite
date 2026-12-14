<script lang="ts">
  import { untrack } from 'svelte';
  import { Autosave } from '../lib/autosave.svelte';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import SettingField from './SettingField.svelte';
  import SaveStatus from './SaveStatus.svelte';
  import SyncMark from './SyncMark.svelte';

  /**
   * A number of days a machine keeps something, as one settings row: the
   * label, then the field and its unit. It saves when the field is left or on
   * Enter, with no Save button, and says so beside the field (`SaveStatus`).
   * A value out of range shows its error while it is typed; left or
   * confirmed, it is refused and the field goes back to the saved number.
   */
  let { store, key, label, hint, fallback, testid, onsaved }: {
    store: Store;
    key: 'threadDoneRetentionDays' | 'threadDeletionRetentionDays';
    label: string;
    hint: string;
    fallback: number;
    testid: string;
    onsaved?: () => Promise<void> | void;
  } = $props();

  let saved = $derived(store.settings?.[key] ?? fallback);
  let days = $state<number | null | undefined>(untrack(() => saved));
  let dirty = false;
  /** What the user typed last and the field refused, said under the row until the next keystroke. */
  let refused = $state<string | null>(null);
  let input = $state<HTMLInputElement | undefined>(undefined);
  $effect(() => {
    const next = saved;
    untrack(() => { if (!dirty) days = next; });
  });
  const valid = $derived(typeof days === 'number' && Number.isInteger(days) && days >= 0 && days <= 3650);

  const save = new Autosave(async () => {
    const value = days as number;
    // The store has already said why in its own error line.
    if (!(await store.saveSettings({ [key]: value }))) throw new Error('');
    if (days === value) dirty = false;
    await onsaved?.();
  });

  /** Left or confirmed: a valid change saves now, an unchanged field lets go, a refused one goes back. */
  function commit() {
    // Letters leave a number field empty, and some engines send no input event for them: refuse them all the same.
    const letters = input?.validity?.badInput === true;
    if (!dirty && valid && !letters) return;
    if (!valid || letters) {
      refused = letters ? '' : input?.value ?? '';
      days = saved;
      // The bound number may not have changed, so the letters would stay on screen.
      if (input) input.value = String(saved);
      dirty = false;
      save.discard();
      return;
    }
    if (days === saved) { dirty = false; return; }
    save.change(key);
  }
</script>

<SettingField title={label} help={hint}
  error={!valid ? strings.settings.deleted.retentionError : refused !== null ? `${fill(refused ? strings.settings.numberRefused : strings.settings.numberNotWhole, { value: refused, saved: String(saved) })} ${strings.settings.deleted.retentionError}` : undefined}>
  {#snippet actions()}<SyncMark {store} {key} />{/snippet}
  {#snippet control(attributes)}
    <span class="field">
      <!-- A save still landing must not say Saved beside the error of what was typed since. -->
      {#if valid && refused === null}<SaveStatus {save} />{/if}
      <input {...attributes} bind:this={input} type="number" inputmode="numeric" min="0" max="3650" step="1" bind:value={days}
        disabled={!store.settings || store.connection !== 'ready'}
        oninput={() => { dirty = true; refused = null; save.discard(); }} onchange={commit} onkeydown={(event) => { if (event.key === 'Enter') commit(); }}
        data-testid={testid} />
      <span class="unit ui-label">{strings.units.days}</span>
    </span>
  {/snippet}
</SettingField>

<style>
  .field { display: inline-flex; flex: none; align-items: center; gap: var(--space-2); }
  input { width: 72px; text-align: right; }
  input[aria-invalid='true'] { border-color: var(--color-danger); }
  .unit { color: var(--color-muted-foreground); font-size: var(--text-sm); }
</style>
