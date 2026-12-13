<script lang="ts">
  import SettingField from './SettingField.svelte';
  import { untrack } from 'svelte';
  import { CircleCheck, ClockFading, Hourglass, Ruler, Timer, TimerOff } from '@lucide/svelte';
  import { AUTO_COMPACT_MOMENTS, AUTO_COMPACT_TOKENS, cacheExpiryMinCacheSeconds, cacheExpiryMinTokens, type AutoCompact, type AutoCompactMoment, type CompactionTarget } from '@boite/contracts';
  import { CompactionWrites, compactionPolicy, type CompactionEdit } from '../lib/compaction-settings';
  import { fill, strings } from '../lib/strings';
  import { formatTokens } from '../lib/format';
  import type { Store } from '../lib/store.svelte';
  import { Autosave, saved, TYPING_MS } from '../lib/autosave.svelte';
  import SyncMark from './SyncMark.svelte';
  import InfoTip from './InfoTip.svelte';
  import SaveStatus from './SaveStatus.svelte';

  /**
   * Automatic compaction: selected idle moments and an independent token limit.
   * The limit triggers at a safe native tool boundary where supported, otherwise
   * between turns. Turn-end and background moments apply from 85% of it, never
   * gating cache expiry.
   */
  let { store, target, embedded = false, writes }: { store: Store; target?: CompactionTarget; embedded?: boolean; writes?: CompactionWrites } = $props();
  const uid = $props.id();
  /** The card's queue, shared with background compaction below; a card of its own when alone. */
  const own = new CompactionWrites();
  const queue = () => writes ?? own;

  /** Start with idle moments only and leave the independent token limit off. */
  const FIRST: AutoCompact = { tokens: null, moments: ['background', 'cache-expiry'] };
  const FIRST_TOKENS = 200_000;
  const PRESETS = [100_000, 200_000, 400_000, 800_000];
  /** The cache-expiry floor's choices: any size (null), then sizes from a mochi's default up. */
  const FLOOR_PRESETS: (number | null)[] = [null, 60_000, 100_000, 200_000];
  /** The shortest cache's choices, in seconds: any lifetime (null), then the providers' own (OpenAI 30 min, Claude 1 h). */
  const LIFE_PRESETS: (number | null)[] = [null, 1800, 3600];
  /** Idle moments, from cache reuse to one that can make a new message wait. */
  const MOMENTS: { id: AutoCompactMoment; icon: typeof Timer; name: string; hint: string; recommended?: true }[] = [
    { id: 'cache-expiry', icon: Timer, name: strings.settings.autoCompactCacheExpiry, hint: strings.settings.autoCompactCacheExpiryHint, recommended: true },
    { id: 'background', icon: Hourglass, name: strings.settings.autoCompactBackground, hint: strings.settings.autoCompactBackgroundHint },
    { id: 'turn-end', icon: CircleCheck, name: strings.settings.autoCompactTurnEnd, hint: strings.settings.autoCompactTurnEndHint }
  ];

  let rule = $derived(compactionPolicy(store.settings, target).autoCompact);
  /** The field as typed, kept while the token limit is off so switching it back on restores it. */
  let tokens = $state<number | null | undefined>(FIRST_TOKENS);
  let dirty = $state(false);
  $effect(() => {
    const next = rule?.tokens ?? null;
    untrack(() => { if (!dirty && next !== null) tokens = next; });
  });
  let valid = $derived(typeof tokens === 'number' && Number.isInteger(tokens) && tokens >= AUTO_COMPACT_TOKENS.min && tokens <= AUTO_COMPACT_TOKENS.max);

  /** A switch saves when it flips; a refusal puts it back. */
  /** Every control builds the whole rule from the saved one, so none moves while a save is on its way. */
  let saving = $state(false);
  let pending = 0;
  function savePolicy(patch: CompactionEdit, machine = store, scope = target) {
    saving = true;
    pending++;
    return queue().save(machine, scope, patch).finally(() => { if (--pending === 0) saving = false; });
  }
  async function save(next: AutoCompact | null, input?: HTMLInputElement, machine = store, scope = target) {
    const ok = await savePolicy({ autoCompact: next }, machine, scope);
    if (!ok && input) input.checked = !input.checked;
    return ok;
  }
  /**
   * A typed edit of the rule, built in the queue from the rule the previous
   * write left, so a limit and a floor saved together both stay. Nothing is
   * sent when the rule is off or `build` returns null.
   */
  function saveRule(build: (current: AutoCompact) => AutoCompact | null, destination: { store: Store; target?: CompactionTarget }) {
    return savePolicy((policy) => {
      const next = policy.autoCompact && build(policy.autoCompact);
      return next ? { autoCompact: next } : null;
    }, destination.store, destination.target);
  }
  /** Removing the last idle moment preserves an independent token limit. */
  function toggleMoment(moment: AutoCompactMoment, input: HTMLInputElement) {
    if (!rule) return;
    const moments = AUTO_COMPACT_MOMENTS.filter((entry) => entry === moment ? input.checked : rule.moments.includes(entry));
    void save(moments.length || rule.tokens !== null ? { ...rule, moments } : null, input);
  }
  /** The switch sends the size as it stands, so an earlier size status or draft no longer applies. */
  async function toggleThreshold(input: HTMLInputElement) {
    if (!rule) return;
    if (input.checked && !valid) tokens = FIRST_TOKENS;
    sizeSave.state = 'idle';
    const next = { ...rule, tokens: input.checked ? tokens as number : null };
    if (await save(next.tokens !== null || next.moments.length ? next : null, input)) dirty = false;
  }
  /**
   * The size saves like every typed setting: after a pause, when the field is
   * left, or when the page goes, from the rule the core holds once a switch's
   * save has landed. The field stays enabled, so a save never takes its focus.
   * It goes to the machine it was typed for: switching machines flushes it
   * while `store` already reads the next one.
   */
  let typedFor: { store: Store; target?: CompactionTarget } | null = null;
  const sizeSave = new Autosave(async () => {
    const destination = typedFor ?? { store, target };
    const sent = tokens as number;
    await saved(saveRule((current) => current.tokens === null || current.tokens === sent ? null : { ...current, tokens: sent }, destination));
    if (tokens === sent) dirty = false;
  }, () => valid ? null : strings.settings.autosave.invalid);
  export async function flush() {
    await sizeSave.flush();
    await floorSave.flush();
    await summarySave.flush();
    await queue().idle();
  }
  $effect(() => () => void sizeSave.flush());
  let summary = $state('');
  let summaryDirty = $state(false);
  let summaryFor: { store: Store; target?: CompactionTarget } | null = null;
  const currentSummary = $derived(compactionPolicy(store.settings, target).compactionSummary ?? '');
  $effect(() => { const value = currentSummary; untrack(() => { if (!summaryDirty) summary = value; }); });
  const summarySave = new Autosave(async () => {
    const destination = summaryFor ?? { store, target };
    const sent = summary;
    await saved(savePolicy({ compactionSummary: sent.trim() || null }, destination.store, destination.target));
    if (summary === sent) summaryDirty = false;
  });
  $effect(() => () => void summarySave.flush());

  /**
   * The smallest context compacted at cache expiry (`AutoCompact.cacheExpiryMinTokens`).
   * A rule that names none shows its type's default; the common card shows a
   * conversation's. Saved like the token limit: after a pause, on leaving the field, or at once from a chip.
   */
  let floorRule = $derived(rule ? cacheExpiryMinTokens(rule, target ?? 'agent') : null);
  /** "Any size" apart from the field: an emptied field is an invalid draft, never a choice of any size. */
  let floorAny = $state(false);
  let floor = $state<number | null | undefined>(null);
  let floorDirty = $state(false);
  $effect(() => { const next = floorRule; untrack(() => { if (floorDirty) return; floorAny = next === null; if (next !== null) floor = next; }); });
  let floorValid = $derived(floorAny || (typeof floor === 'number' && Number.isInteger(floor) && floor >= AUTO_COMPACT_TOKENS.min && floor <= AUTO_COMPACT_TOKENS.max));
  /** The mochis' cold wake uses the floor without the moment, so their card always shows it. */
  let showFloor = $derived(!!rule && (rule.moments.includes('cache-expiry') || target === 'bot'));
  let floorFor: { store: Store; target?: CompactionTarget } | null = null;
  const floorSave = new Autosave(async () => {
    const destination = floorFor ?? { store, target };
    const sent = floorAny ? null : floor as number;
    await saved(saveRule((current) => current.cacheExpiryMinTokens === sent ? null : { ...current, cacheExpiryMinTokens: sent }, destination));
    if ((floorAny ? null : floor) === sent) floorDirty = false;
  }, () => floorValid ? null : strings.settings.autosave.invalid);
  $effect(() => () => void floorSave.flush());
  /** `pick`: a chip's choice; the field passes none, its value is already bound. */
  function typeFloor(delay: number, pick?: number | null) {
    if (pick === null) floorAny = true;
    else if (pick !== undefined) { floorAny = false; floor = pick; }
    floorDirty = true;
    floorFor = { store, target };
    floorSave.change('', delay);
  }

  /**
   * A number field takes no `maxlength`: 50 digits went in and the field showed a fragment of them. Digits past the
   * largest limit's are dropped as they come. True when it cut some.
   */
  function capDigits(input: HTMLInputElement): boolean {
    const digits = input.value.replace(/\D/g, '');
    if (digits.length <= String(AUTO_COMPACT_TOKENS.max).length) return false;
    input.value = digits.slice(0, String(AUTO_COMPACT_TOKENS.max).length);
    return true;
  }

  /**
   * The shortest prompt cache compacted at cache expiry
   * (`AutoCompact.cacheExpiryMinCacheSeconds`), beside the floor and shown when
   * it is. A chip saves at once; a lifetime saved elsewhere gets a chip of its own.
   */
  let life = $derived(rule ? cacheExpiryMinCacheSeconds(rule) : null);
  let lifeChoices = $derived(life === null || LIFE_PRESETS.includes(life) ? LIFE_PRESETS : [...LIFE_PRESETS, life].sort((a, b) => (a ?? 0) - (b ?? 0)));
  function lifeName(seconds: number | null): string {
    if (seconds === null) return strings.settings.autoCompactMinCacheAny;
    return seconds % 3600 === 0 ? fill(strings.settings.autoCompactMinCacheHours, { n: String(seconds / 3600) })
      : fill(strings.settings.autoCompactMinCacheMinutes, { n: String(Math.round(seconds / 60)) });
  }
  function pickLife(seconds: number | null) {
    void saveRule((current) => cacheExpiryMinCacheSeconds(current) === seconds ? null : { ...current, cacheExpiryMinCacheSeconds: seconds }, { store, target });
  }

  function typeTokens(delay: number, value = tokens) {
    tokens = value;
    dirty = true;
    typedFor = { store, target };
    sizeSave.change('', delay);
  }
</script>

<!-- The core's own behaviour on the owner's machine, so a paired device does not see it. -->
{#if store.owner}
  <section class:card={!embedded} id="settings-auto-compact" data-testid="auto-compact-settings">
    <label for="{uid}-on" class="master">
      <span class="words">
        <h2 class="ui-label-box"><span class="ui-label" id="{uid}-on-name">{strings.settings.autoCompact}</span><InfoTip topic={strings.settings.autoCompact} text={strings.settings.autoCompactHint} /><SyncMark {store} key={target ? 'compactionByType' : 'autoCompact'} /></h2>
        <span class="effect" id="{uid}-on-effect">{strings.settings.effects.autoCompact}</span>
      </span>
      <input id="{uid}-on" aria-labelledby="{uid}-on-name" aria-describedby="{uid}-on-effect" type="checkbox" role="switch" data-testid="auto-compact-on"
        checked={rule !== null} disabled={!store.settings || saving} onchange={(event) => void save(event.currentTarget.checked ? FIRST : null, event.currentTarget)} />
    </label>

    {#if rule}
      <h3>{strings.settings.autoCompactWhen}</h3>
      <div class="options">
        {#each MOMENTS as moment (moment.id)}
          {@const Icon = moment.icon}
          {@const on = rule.moments.includes(moment.id)}
          <label for="{uid}-{moment.id}" class="option" class:on>
            <span class="icon"><Icon size={18} strokeWidth={1.75} /></span>
            <span class="words">
              <span class="name"><span class="ui-label" id="{uid}-{moment.id}-name">{moment.name}</span><InfoTip topic={moment.name} text={moment.hint} />{#if moment.recommended}<span class="badge ui-label-box"><span class="ui-label">{strings.settings.autoCompactRecommended}</span></span>{/if}</span>
            </span>
            <input id="{uid}-{moment.id}" aria-labelledby="{uid}-{moment.id}-name" type="checkbox" role="switch" data-testid="auto-compact-{moment.id}"
              checked={on} disabled={saving} onchange={(event) => toggleMoment(moment.id, event.currentTarget)} />
          </label>
        {/each}
      </div>

      <h3>{strings.settings.autoCompactCondition}</h3>
      <div class="options">
        <div class="option" class:on={rule.tokens !== null}>
          <span class="icon"><Ruler size={18} strokeWidth={1.75} /></span>
          <span class="words">
            <!-- Only the words label the switch: a retry beside them must not flip it. -->
            <span class="name"><label for="{uid}-threshold" class="ui-label" id="{uid}-threshold-name">{strings.settings.autoCompactThreshold}</label><InfoTip topic={strings.settings.autoCompactThreshold} text={rule.tokens === null ? strings.settings.autoCompactThresholdOff : strings.settings.autoCompactThresholdHint} />{#if rule.tokens !== null}<SaveStatus save={sizeSave} />{/if}</span>
            {#if rule.tokens !== null}
              <span class="size">
                <span class="presets" role="group" aria-label={strings.settings.autoCompactThreshold}>
                  {#each PRESETS as preset (preset)}
                    <button type="button" class="ui-chip" class:picked={tokens === preset} aria-pressed={tokens === preset} data-testid="auto-compact-preset-{preset}"
                      onclick={() => typeTokens(0, preset)}><span class="ui-label">{formatTokens(preset)}</span></button>
                  {/each}
                </span>
                <span class="field">
                  <input id="{uid}-tokens" type="number" inputmode="numeric" min={AUTO_COMPACT_TOKENS.min} max={AUTO_COMPACT_TOKENS.max} step="1000"
                    data-testid="auto-compact-tokens" aria-label={strings.settings.autoCompactThreshold} aria-invalid={!valid}
                    aria-describedby={valid ? undefined : `${uid}-tokens-error`} bind:value={tokens}
                    oninput={(event) => { if (capDigits(event.currentTarget)) tokens = Number(event.currentTarget.value); typeTokens(TYPING_MS); }} onchange={() => void sizeSave.flush()} />
                  <span class="unit ui-label">{strings.settings.autoCompactUnit}</span>
                </span>
              </span>
              {#if !valid}
                <span class="field-error" id="{uid}-tokens-error" data-testid="auto-compact-tokens-error">{fill(strings.settings.numberRange, { min: String(AUTO_COMPACT_TOKENS.min), max: String(AUTO_COMPACT_TOKENS.max) })}</span>
              {/if}
            {/if}
          </span>
          <input id="{uid}-threshold" aria-labelledby="{uid}-threshold-name" type="checkbox" role="switch" data-testid="auto-compact-threshold"
            checked={rule.tokens !== null} disabled={saving} onchange={(event) => void toggleThreshold(event.currentTarget)} />
        </div>
        {#if showFloor}
          <div class="option on" data-testid="auto-compact-floor">
            <span class="icon"><TimerOff size={18} strokeWidth={1.75} /></span>
            <span class="words">
              <span class="name"><label for="{uid}-floor" class="ui-label" id="{uid}-floor-name">{strings.settings.autoCompactFloor}</label><InfoTip topic={strings.settings.autoCompactFloor} text={strings.settings.autoCompactFloorHint} /><SaveStatus save={floorSave} /></span>
              <span class="size">
                <span class="presets" role="group" aria-label={strings.settings.autoCompactFloor}>
                  {#each FLOOR_PRESETS as preset (preset ?? 'any')}
                    <button type="button" class="ui-chip" class:picked={preset === null ? floorAny : !floorAny && floor === preset} aria-pressed={preset === null ? floorAny : !floorAny && floor === preset} data-testid="auto-compact-floor-preset-{preset ?? 'any'}"
                      onclick={() => typeFloor(0, preset)}><span class="ui-label">{preset === null ? strings.settings.autoCompactFloorAny : formatTokens(preset)}</span></button>
                  {/each}
                </span>
                {#if !floorAny}
                  <span class="field">
                    <input id="{uid}-floor" type="number" inputmode="numeric" min={AUTO_COMPACT_TOKENS.min} max={AUTO_COMPACT_TOKENS.max} step="1000"
                      data-testid="auto-compact-floor-tokens" aria-labelledby="{uid}-floor-name" aria-invalid={!floorValid}
                      aria-describedby={floorValid ? undefined : `${uid}-floor-error`} bind:value={floor}
                      oninput={(event) => { if (capDigits(event.currentTarget)) floor = Number(event.currentTarget.value); typeFloor(TYPING_MS); }} onchange={() => void floorSave.flush()} />
                    <span class="unit ui-label">{strings.settings.autoCompactUnit}</span>
                  </span>
                {/if}
              </span>
              {#if !floorValid}
                <span class="field-error" id="{uid}-floor-error" data-testid="auto-compact-floor-error">{fill(strings.settings.numberRange, { min: String(AUTO_COMPACT_TOKENS.min), max: String(AUTO_COMPACT_TOKENS.max) })}</span>
              {/if}
            </span>
          </div>
          <div class="option on" data-testid="auto-compact-min-cache">
            <span class="icon"><ClockFading size={18} strokeWidth={1.75} /></span>
            <span class="words">
              <span class="name"><span class="ui-label" id="{uid}-life-name">{strings.settings.autoCompactMinCache}</span><InfoTip topic={strings.settings.autoCompactMinCache} text={strings.settings.autoCompactMinCacheHint} /></span>
              <span class="size">
                <span class="presets" role="group" aria-labelledby="{uid}-life-name">
                  {#each lifeChoices as preset (preset ?? 'any')}
                    <button type="button" class="ui-chip" class:picked={life === preset} aria-pressed={life === preset} disabled={saving} data-testid="auto-compact-min-cache-preset-{preset ?? 'any'}"
                      onclick={() => pickLife(preset)}><span class="ui-label">{lifeName(preset)}</span></button>
                  {/each}
                </span>
              </span>
            </span>
          </div>
        {/if}
      </div>
    {/if}
    <div class="summary">
      <SettingField title={strings.settings.compactionSummary} help={strings.settings.compactionSummaryHint}>
        {#snippet actions()}<SaveStatus save={summarySave} /><SyncMark {store} key={target ? 'compactionByType' : 'compactionSummary'} />{/snippet}
        {#snippet control(attributes)}
          <textarea {...attributes} data-testid="compaction-summary" rows="3" bind:value={summary} disabled={!store.settings}
            placeholder={strings.settings.compactionSummaryPlaceholder}
            oninput={() => { summaryDirty = true; summaryFor = { store, target }; summarySave.change('', TYPING_MS); }}
            onblur={() => void summarySave.flush()}></textarea>
        {/snippet}
      </SettingField>
    </div>
  </section>
{/if}

<style>
  .summary { margin-top: var(--space-5); }
  textarea { width: 100%; min-height: 80px; resize: vertical; }
  .master { display: flex; align-items: flex-start; justify-content: space-between; gap: 20px; cursor: pointer; }
  .master .words { display: grid; gap: 6px; flex: 1; min-width: 0; }
  .effect { color: var(--color-muted-foreground); font-size: var(--text-sm); line-height: 1.5; }
  .master .words h2 { margin: 0; }
  h3 { margin: var(--space-6) 0 var(--space-2); color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 600; }
  .options { display: grid; gap: 8px; }
  /* Icon, name, help and switch share the first line. */
  .option { display: grid; grid-template-columns: 34px minmax(0, 1fr) auto; align-items: center; column-gap: 14px; row-gap: 4px; padding: 14px 16px; border: 1px solid var(--color-border); border-radius: var(--radius-md); background: var(--color-surface-2); transition: border-color var(--dur-2), background var(--dur-2); }
  .option .words { display: contents; }
  label.option { cursor: pointer; }
  .option.on { border-color: var(--color-muted-foreground); background: var(--color-active); }
  .icon { display: grid; place-items: center; grid-column: 1; grid-row: 1; width: 34px; height: 34px; border-radius: var(--radius-sm); background: var(--color-surface); border: 1px solid var(--color-border); color: var(--color-muted-foreground); transition: color var(--dur-2); }
  .option.on .icon { color: var(--color-foreground); }
  .name { display: flex; align-items: center; flex-wrap: wrap; gap: 4px 8px; grid-column: 2; grid-row: 1; color: var(--color-foreground); font-size: var(--text-base); font-weight: 400; }
  .badge { padding: 1px 7px; border-radius: var(--radius-sm); background: var(--color-active); color: var(--color-foreground); font-size: var(--text-xs); font-weight: 600; white-space: nowrap; }
  .option > input { grid-column: 3; grid-row: 1; }
  .size, .field-error { grid-column: 2; }
  .size { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; margin-top: 8px; }
  .presets { display: flex; flex-wrap: wrap; gap: 6px; }
  .ui-chip.picked { border-color: var(--color-muted-foreground); color: var(--color-foreground); }
  .field { display: flex; align-items: center; gap: 8px; }
  input[type='number'] { width: 120px; text-align: right; }
  input[aria-invalid='true'] { border-color: var(--color-danger); }
  .unit { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .field-error { color: var(--color-danger); font-size: var(--text-sm); }
  /* The threshold controls use the whole tile on a phone. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .size, .field-error { grid-column: 1 / -1; }
  }
</style>
