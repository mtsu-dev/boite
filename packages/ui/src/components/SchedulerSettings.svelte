<script lang="ts">
  import { untrack } from 'svelte';
  import InfoTip from './InfoTip.svelte';
  import SaveStatus from './SaveStatus.svelte';
  import CardScope from './CardScope.svelte';
  import { Autosave, typed } from '../lib/autosave.svelte';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  let { store }: { store: Store } = $props();
  const uid = $props.id();

  type NumberKey = 'warmProcessMinutes';
  /** The ranges the inputs offer, checked here so a bad value never reaches the core as a raw refusal. */
  const FIELDS: { key: NumberKey; min: number; max: number }[] = [
    { key: 'warmProcessMinutes', min: 0, max: 120 }
  ];
  const DEFAULTS: Record<NumberKey, number> = { warmProcessMinutes: 5 };

  let values = $state<Record<NumberKey, number | null | undefined>>({ ...DEFAULTS });
  let dirty = $state(false);
  /** A value left in a field that refuses it: the field went back to the saved number, and the row says what was refused. */
  let refused = $state<{ key: NumberKey; value: string } | null>(null);

  // The fields follow the core while nothing typed waits to be saved: a card
  // mounted before the settings arrive would otherwise save its defaults over them.
  $effect(() => {
    const settings = store.settings;
    if (!settings) return;
    untrack(() => {
      if (!dirty) values = { warmProcessMinutes: settings.warmProcessMinutes };
    });
  });

  function valid(key: NumberKey): boolean {
    const field = FIELDS.find((f) => f.key === key)!;
    const value = values[key];
    return typeof value === 'number' && Number.isInteger(value) && value >= field.min && value <= field.max;
  }
  let allValid = $derived(FIELDS.every((field) => valid(field.key)));

  function label(key: NumberKey): string {
    return strings.settings[key];
  }

  const HINTS: Record<NumberKey, 'warmProcessMinutesHint'> = {
    warmProcessMinutes: 'warmProcessMinutesHint'
  };

  const save = new Autosave(async () => {
    const sent = values.warmProcessMinutes;
    if (!await store.saveSettings({ warmProcessMinutes: sent! })) throw new Error('');
    if (values.warmProcessMinutes === sent) dirty = false;
  }, () => allValid && store.settings ? null : strings.settings.autosave.invalid);
  $effect(() => () => void save.flush());

  /** Left with a value it refuses, a field goes back to what the core has rather than hold the whole card unsaved. */
  function leave(key: NumberKey, input: HTMLInputElement) {
    // Letters leave a number field empty: they are refused as not a number, never named as '?'.
    const letters = input.validity?.badInput === true;
    if ((valid(key) && !letters) || !store.settings) {
      void save.flush();
      return;
    }
    refused = { key, value: letters ? '' : input.value };
    values = { warmProcessMinutes: store.settings.warmProcessMinutes };
    // The bound number may not have changed, so letters would stay on screen.
    input.value = String(store.settings.warmProcessMinutes);
    dirty = false;
    save.discard();
  }

</script>

<!-- The whole card is the owner's machine, so a paired device does not see it. -->
{#if store.owner}
  <section class="card" id="settings-execution" data-testid="scheduler-settings">
    <h2><span class="ui-label">{strings.settings.execution}</span><CardScope {store} /><SaveStatus {save} /></h2>
    <!-- One settings row a number: its name at the start, a field sized to the number at the end. -->
    <div class="fields">
      {#each FIELDS as field (field.key)}
        <label class="switch-row number-row">
          <span class="text"><span class="ui-label-box"><span class="ui-label">{label(field.key)}</span><InfoTip topic={label(field.key)} text={strings.settings[HINTS[field.key]]} /></span></span>
          <input
            type="number"
            min={field.min}
            max={field.max}
            step="1"
            data-testid="setting-{field.key}"
            aria-invalid={!valid(field.key)}
            aria-describedby={valid(field.key) ? undefined : `${uid}-${field.key}-error`}
            bind:value={values[field.key]}
            oninput={() => { dirty = true; refused = null; typed(save).oninput(); }}
            onchange={(event) => leave(field.key, event.currentTarget)}
          />
          {#if !valid(field.key)}
            <span class="field-error" id="{uid}-{field.key}-error" data-testid="setting-error-{field.key}">{fill(strings.settings.numberRange, { min: String(field.min), max: String(field.max) })}</span>
          {:else if refused?.key === field.key}
            <span class="field-error" role="alert" data-testid="setting-error-{field.key}">{fill(refused.value ? strings.settings.numberRefused : strings.settings.numberNotWhole, { value: refused.value, saved: String(values[field.key]) })} {fill(strings.settings.numberRange, { min: String(field.min), max: String(field.max) })}</span>
          {/if}
        </label>
      {/each}
    </div>
  </section>
{/if}

<style>
  /* The row wraps only for its error, which takes the line under the name and the field. */
  .number-row { flex-wrap: wrap; }

  input[type='number'] {
    flex: none;
    width: 7rem;
    text-align: end;
    font-variant-numeric: tabular-nums;
  }

  input[aria-invalid='true'] {
    border-color: var(--color-danger);
  }

  .field-error {
    display: block;
    flex-basis: 100%;
    margin-top: calc(-1 * var(--space-2));
    color: var(--color-danger);
    font-size: var(--text-sm);
  }
</style>
