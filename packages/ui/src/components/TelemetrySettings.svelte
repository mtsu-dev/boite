<script lang="ts">
  import { lockedBy } from '../lib/policy';
  import InfoTip from './InfoTip.svelte';
  import PolicyLock from './PolicyLock.svelte';
  import type { TelemetryState } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { recall } from '../lib/page-memory';
  import { RpcErrorCode } from '@boite/contracts';
  import { errorText } from '../lib/errors';
  import { RpcFailure } from '../lib/rpc-error';
  import { strings } from '../lib/strings';

  let { store }: { store: Store } = $props();
  const uid = $props.id();
  let consent: TelemetryState | null = $state.raw(recall(() => store, 'telemetry', () => consent));
  let error = $state('');
  let busy = $state(false);
  /** The admin policy's ceiling: `off` locks both switches, `basic` the enhanced one. */
  const ceiling = $derived(lockedBy(store.policy, 'analytics') ? store.policy?.values.analytics ?? null : null);
  $effect(() => {
    const client = store.client;
    if (!client || !store.owner || store.connection !== 'ready') return;
    let active = true;
    void store.telemetryState().then(value => { if (active) consent = value; })
      .catch(reason => { if (active) error = errorText(reason); });
    // The choice is the machine's: another window or the phone may change it while this card stays open.
    // Looking again when this window comes back keeps the card on that one choice, quietly.
    const reread = () => {
      if (busy || document.visibilityState === 'hidden') return;
      void store.telemetryState(false).then(value => { if (active && !busy) consent = value; }, () => {});
    };
    window.addEventListener('focus', reread);
    document.addEventListener('visibilitychange', reread);
    return () => { active = false; window.removeEventListener('focus', reread); document.removeEventListener('visibilitychange', reread); };
  });

  async function change(mode: TelemetryState['mode']) {
    const client = store.client;
    if (!client) return;
    busy = true; error = '';
    try { const value = await store.configureTelemetry(mode); if (store.client === client) consent = value; }
    catch (reason) { if (store.client === client) error = errorText(reason); }
    finally { busy = false; }
  }

  /** The relay these buttons need did not answer: a state to wait out, said in words. */
  const relayDown = (reason: unknown) => reason instanceof RpcFailure && reason.code === RpcErrorCode.Unavailable;

  async function dataAction(action: 'export' | 'retryForget') {
    const client = store.client;
    if (!client) return;
    busy = true; error = '';
    try {
      if (action === 'retryForget') { const value = await store.retryTelemetryDeletion(); if (store.client === client) consent = value; }
      else {
        const result = await store.exportTelemetry();
        if (store.client !== client) return;
        const url = URL.createObjectURL(new Blob([JSON.stringify(result, null, 2)], { type: 'application/json' }));
        const link = document.createElement('a'); link.href = url; link.download = 'boite-telemetry.json'; link.click();
        setTimeout(() => URL.revokeObjectURL(url), 1000);
      }
    } catch (reason) { if (store.client === client) error = relayDown(reason) ? strings.telemetry.relayDown : errorText(reason); }
    finally { busy = false; }
  }
</script>

{#if store.owner}
  <section class="card" id="settings-privacy" data-testid="telemetry-settings">
    <h2 class="ui-label-box"><span class="ui-label">{strings.telemetry.heading}</span><InfoTip topic={strings.telemetry.heading} text={`${strings.telemetry.description} ${strings.telemetry.choiceNotice}`} testid="telemetry-choice-notice" /></h2>
    <!-- The rows are there at once, their switches once the machine has said how they stand: what is under the card stays put. -->
    {#if consent || !error}
      {#if consent && !consent.configured}<p class="hint">{strings.telemetry.unconfigured}</p>
      <!-- Only a core that knows the owner has not picked says so; an older one may already send. -->
      {:else if consent?.undecided}<p class="hint" data-testid="telemetry-undecided">{strings.telemetry.undecided}</p>{/if}
      <label for="{uid}-basic" class="switch-row">
        <span class="text"><span class="ui-label-box"><span class="ui-label" id="{uid}-basic-name">{strings.telemetry.basic}</span><InfoTip topic={strings.telemetry.basic} text={strings.telemetry.basicHint} />{#if ceiling === 'off'}<PolicyLock {store} keys={['analytics']} />{/if}</span><span class="hint" id="{uid}-basic-effect">{strings.settings.effects.telemetryBasic}</span></span>
        {#if consent}<input id="{uid}-basic" aria-labelledby="{uid}-basic-name" aria-describedby="{uid}-basic-effect" type="checkbox" role="switch" data-testid="telemetry-basic" checked={consent.mode !== 'off'} disabled={busy || ceiling === 'off'}
          onchange={event => void change(event.currentTarget.checked ? 'basic' : 'off')} />
        {:else}<span class="switch" aria-hidden="true"></span>{/if}
      </label>
      <label for="{uid}-enhanced" class="switch-row">
        <span class="text"><span class="ui-label-box"><span class="ui-label" id="{uid}-enhanced-name">{strings.telemetry.enhanced}</span><InfoTip topic={strings.telemetry.enhanced} text={strings.telemetry.enhancedHint} /><PolicyLock {store} keys={['analytics']} /></span><span class="hint" id="{uid}-enhanced-effect">{strings.settings.effects.telemetryEnhanced}</span></span>
        {#if consent}<input id="{uid}-enhanced" aria-labelledby="{uid}-enhanced-name" aria-describedby="{uid}-enhanced-effect" type="checkbox" role="switch" data-testid="telemetry-enhanced" checked={consent.mode === 'enhanced'} disabled={busy || ceiling !== null}
          onchange={event => void change(event.currentTarget.checked ? 'enhanced' : 'basic')} />
        {:else}<span class="switch" aria-hidden="true"></span>{/if}
      </label>
      {#if consent?.pendingDeletion}<p class="hint">{strings.telemetry.pending}</p>{/if}
      {#if consent && (consent.mode === 'enhanced' || consent.pendingDeletion)}<div class="actions">
        <!-- A build without a relay has nothing to export or delete there: the line at the top of the card says why. -->
        {#if consent.mode === 'enhanced'}<button data-testid="telemetry-export" disabled={busy || !consent.configured} title={consent.configured ? undefined : strings.telemetry.unconfigured} onclick={() => void dataAction('export')}><span class="ui-label">{strings.telemetry.export}</span></button>{/if}
        {#if consent.pendingDeletion}<button data-testid="telemetry-retry" disabled={busy || ceiling === 'off' || !consent.configured} title={consent.configured ? undefined : strings.telemetry.unconfigured} onclick={() => void dataAction('retryForget')}><span class="ui-label">{strings.telemetry.retry}</span></button>{/if}
      </div>{/if}
    {/if}
    {#if error}<p role="alert" data-testid="telemetry-error">{error}</p>{/if}
  </section>
{/if}

<style>
  .switch-row { display: flex; align-items: center; justify-content: space-between; gap: 20px; padding: 12px 0; }
  .switch-row + .switch-row { border-top: 1px solid var(--color-border); }
  .switch { visibility: hidden; }
  .text { color: var(--color-foreground); font-size: var(--text-base); margin: 0; }
  .hint { display: block; color: var(--color-muted-foreground); font-size: var(--text-sm); line-height: 1.5; margin-top: 4px; }
  /* A row of the card like the switches above it: the same air over and under its buttons. */
  .actions { display: flex; gap: 8px; flex-wrap: wrap; padding: var(--space-3) 0; }
  [role=alert] { color: var(--color-danger); overflow-wrap: anywhere; }
</style>
